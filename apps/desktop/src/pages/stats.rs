//! Stats: where the space went, for people who like numbers.

use super::{line, page, quiet, strong};
use crate::{
    control::control,
    model::group_names,
    parts::{Look, button, heading, headline, link, path, say, say_code, segments, swatch},
    shell::{Page, Shell, on},
    stats::{DAY, DAYS, Grew, Month, QUESTIONS, Stats, long_day, short_day},
    theme::{HEADING, LEAD, SMALL, TITLE},
    words::{count, exact, many, short, size},
};
use bb_engine::bb_store::Every;
use gpui::{
    AnyElement, Bounds, ClickEvent, Context, FontWeight, IntoElement, MouseMoveEvent, Pixels, Role, SharedString, canvas, div, fill, point, prelude::*, px,
};
use std::{cell::Cell, rc::Rc};

const CHART: f32 = 220.;
/// The line of a heading with a switch beside it, and of the heading next to that.
const HEAD: f32 = 34.;
/// Room for the amounts beside the chart.
const GUTTER: f32 = 62.;

/// The top of a scale, and the step between its lines.
fn scale(most: u64) -> (u64, u64) {
    let steps = [1u64, 2, 5].into_iter().cycle().zip((0..5).flat_map(|p| [p; 3])).map(|(n, p)| n * 10u64.pow(p) * 1_000_000_000);
    let step = steps.into_iter().find(|s| most.div_ceil(*s) <= 4).unwrap_or(most.max(4) / 4);
    (step * most.div_ceil(step).max(1), step)
}

/// How wide each column of an answer is, and whether it holds numbers. Long text shares what is left.
fn widths(names: &[String], rows: &[Vec<String>]) -> Vec<(Option<f32>, bool)> {
    /// One letter of the code font.
    const LETTER: f32 = 8.2;
    let one = |(i, name): (usize, &String)| {
        let column: Vec<&str> = rows.iter().filter_map(|r| r.get(i)).map(String::as_str).collect();
        let longest = column.iter().copied().chain([name.as_str()]).map(|c| c.chars().count()).max().unwrap_or(0);
        let is_number = !column.is_empty() && column.iter().all(|c| c.is_empty() || c.parse::<f64>().is_ok());
        ((longest <= 26).then_some(longest as f32 * LETTER + 2.), is_number)
    };
    names.iter().enumerate().map(one).collect()
}

impl Shell {
    pub fn stats_page(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let Some(stats) = self.stats.clone() else { return page("stats-page", cx).child(quiet("Reading the history", t)) };
        let free = self.disk.0;
        let (title, words) = match (stats.pace(), stats.full_in(free)) {
            (Some(pace), Some(days)) if days < 366 => {
                (format!("Your disk will be full in {}.", many(days, "day")), format!("{} free now, and about {} less every day.", size(free), size(pace)))
            }
            (Some(_), _) => ("Room for over a year.".into(), format!("{} free now, and hardly less every day.", size(free))),
            _ if stats.totals.freed > 0 => (
                format!("{} removed so far.", size(stats.totals.freed)),
                "After a few days in the background, Byebytes can say when your disk will be full.".into(),
            ),
            _ => ("No history yet.".into(), "This page fills up as Byebytes looks and cleans. Everything stays on this computer.".into()),
        };
        let offer = self.known.settings.clean == Every::Off;
        page("stats-page", cx).child(
            div()
                .max_w(px(1400.))
                .mx_auto()
                .flex()
                .flex_col()
                .gap(px(40.))
                .child(
                    div().flex().flex_col().gap(px(8.)).child(headline("title", &[title], TITLE, t)).child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .text_size(px(LEAD))
                            .child(say("sub", words).text_color(t.ink2))
                            .when(offer, |d| d.child(link("set-up", "Set up a weekly cleanup", t, on(cx, |this, _, cx| this.go(Page::Schedule, cx))))),
                    ),
                )
                .child(self.free_space(&stats, cx))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(56.))
                        .child(div().flex_1().min_w_0().child(self.what_grew(&stats, cx)))
                        .child(div().flex_none().w(gpui::relative(0.41)).child(self.grows_back(&stats))),
                )
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(56.))
                        .child(div().flex_1().min_w_0().child(self.by_month(&stats, cx)))
                        .child(div().flex_none().w(gpui::relative(0.41)).child(self.records(&stats))),
                )
                .child(self.ask_yourself(cx)),
        )
    }

    fn free_space(&self, stats: &Rc<Stats>, cx: &Context<Self>) -> AnyElement {
        let t = self.theme;
        if stats.samples.len() < 2 {
            return div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(heading("free", "Free space"))
                .child(say("free-none", "Byebytes writes this down every few minutes while it runs in the background.").text_color(t.ink2))
                .into_any_element();
        }
        let start = stats.samples.first().map_or(0, |s| s.0);
        let end = stats.now;
        let past = end.saturating_sub(start).max(1);
        let free_now = stats.samples.last().map_or(0, |s| s.1);
        // Where the line goes from here, if nothing is cleaned: up to a quarter of the past.
        let full = stats.full_in(free_now).map(|days| days * DAY).filter(|until| *until <= past / 4);
        let took = past + full.map_or(0, |until| until.max(past / 12));
        let most = stats.samples.iter().map(|s| s.1).max().unwrap_or(1);
        let (top, step) = scale(most);
        let x = move |time: u64, width: Pixels| width * (time.saturating_sub(start) as f32 / took as f32).min(1.0);
        let y = move |bytes: u64| px(CHART * (1.0 - bytes as f32 / top as f32));
        let picked = self.day.and_then(|i| stats.samples.get(i).copied());
        let now_text = match picked {
            Some((time, free)) => format!("{}: {} free", long_day(time), size(free)),
            None => format!("{} free now", size(self.disk.0)),
        };
        let place: Rc<Cell<Bounds<Pixels>>> = Rc::default();
        let (seen, data, over) = (place.clone(), stats.clone(), stats.clone());
        let draw = canvas(
            |_, _, _| {},
            move |area, (), window, _| {
                seen.set(area);
                for level in 0..=top / step {
                    let at = area.origin + point(px(0.), y(level * step));
                    window.paint_quad(fill(Bounds::new(at, gpui::size(area.size.width, px(1.))), t.line));
                }
                // A new line starts after each cleanup.
                let mut cuts = data.cleanups.iter().map(|c| c.time).peekable();
                let mut path = gpui::PathBuilder::stroke(px(2.));
                let mut pen_is_down = false;
                let mut drawn = vec![];
                for (time, free) in &data.samples {
                    while cuts.next_if(|c| c <= time).is_some() {
                        if pen_is_down {
                            drawn.push(std::mem::replace(&mut path, gpui::PathBuilder::stroke(px(2.))));
                        }
                        pen_is_down = false;
                    }
                    let to = area.origin + point(x(*time, area.size.width), y(*free));
                    if pen_is_down {
                        path.line_to(to)
                    } else {
                        path.move_to(to)
                    }
                    pen_is_down = true;
                }
                drawn.push(path);
                for path in drawn.into_iter().filter_map(|p| p.build().ok()) {
                    window.paint_path(path, t.ink);
                }
                if let Some(until) = full {
                    let mut ahead = gpui::PathBuilder::stroke(px(2.)).dash_array(&[px(5.), px(5.)]);
                    ahead.move_to(area.origin + point(x(end, area.size.width), y(free_now)));
                    ahead.line_to(area.origin + point(x(end + until, area.size.width), y(0)));
                    if let Ok(path) = ahead.build() {
                        window.paint_path(path, t.amber_text);
                    }
                }
                for c in &data.cleanups {
                    let (from, to) = (y(c.after.max(c.before)), y(c.before));
                    let at = area.origin + point(x(c.time, area.size.width) - px(2.), from);
                    window.paint_quad(fill(Bounds::new(at, gpui::size(px(4.), to - from)), t.mark(0)).corner_radii(px(2.)));
                }
                if let Some((time, free)) = picked {
                    let at = area.origin + point(x(time, area.size.width), px(0.));
                    window.paint_quad(fill(Bounds::new(at, gpui::size(px(1.), area.size.height)), t.ink2));
                    let dot = Bounds::centered_at(at + point(px(0.), y(free)), gpui::size(px(9.), px(9.)));
                    window.paint_quad(fill(dot, t.ink).corner_radii(px(5.)));
                }
            },
        )
        .size_full();
        let labels = (0..=top / step)
            .map(|level| quiet(size(level * step), &t).absolute().left_0().top(y(level * step) - px(9.)).text_size(px(SMALL)).line_height(px(18.)));
        // Names only where there is room for them: the largest cleanups, not too close together.
        let mut largest = stats.cleanups.clone();
        largest.sort_by_key(|c| std::cmp::Reverse(c.freed));
        let mut named: Vec<bb_engine::bb_store::Cleanup> = vec![];
        for c in largest {
            if named.len() < 5 && named.iter().all(|n| n.time.abs_diff(c.time) > past / 8) {
                named.push(c);
            }
        }
        let names = named.into_iter().map(|c| {
            // To the left of the jump, where the line is lower down.
            let along = c.time.saturating_sub(start) as f32 / took as f32;
            let tag = div().absolute().top(y(c.after.max(c.before)) - px(6.)).text_size(px(SMALL)).line_height(px(18.));
            let tag = if along < 0.12 {
                tag.left(gpui::relative(along)).ml(px(10.)).mt(px(-22.))
            } else {
                tag.right(gpui::relative(1.0 - along)).mr(px(10.)).text_right()
            };
            tag.child(strong(format!("+{}", size(c.freed)))).child(quiet(short_day(c.time), &t))
        });
        let days = past / DAY;
        let today = past as f32 / took as f32;
        let marks = (0..=4u64).map(|i| {
            let mark = div().absolute().top_0();
            if i == 4 {
                mark.right(gpui::relative(1. - today)).child("Today")
            } else {
                mark.left(gpui::relative(i as f32 / 4.0 * today)).child(short_day(start + past / 4 * i))
            }
        });
        // Right above the dashed line.
        let warns = full.map(|until| {
            let tag = div()
                .absolute()
                .right_0()
                .top((y(free_now) - px(44.)).max(px(0.)))
                .text_right()
                .text_size(px(SMALL))
                .line_height(px(18.))
                .text_color(t.amber_text);
            tag.child(strong("Full")).child(short_day(end + until))
        });
        let first = if days >= DAYS - 1 { format!("Free space, last {DAYS} days") } else { format!("Free space, last {}", many(days.max(1), "day")) };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(div().flex().justify_between().items_baseline().child(heading("free", first)).child(say("free-now", now_text)))
            .child(
                div()
                    .id("free-chart")
                    .role(Role::Image)
                    .aria_label(SharedString::from(format!("Free space from {} to today. Now {}.", long_day(start), size(self.disk.0))))
                    .relative()
                    .w_full()
                    .h(px(CHART + 24.))
                    .pt(px(24.))
                    .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                        let area = place.get();
                        let along = ((event.position.x - area.left()) / area.size.width.max(px(1.))).clamp(0.0, 1.0);
                        let time = start + (took as f32 * along) as u64;
                        let near = over.samples.iter().enumerate().min_by_key(|(_, s)| s.0.abs_diff(time)).map(|(i, _)| i);
                        if this.day != near {
                            this.day = near;
                            cx.notify();
                        }
                    }))
                    .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                        if !inside {
                            this.day = None;
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .children(labels)
                            .child(div().relative().h_full().ml(px(GUTTER)).child(draw).children(names).children(warns)),
                    ),
            )
            .child(div().relative().h(px(20.)).ml(px(GUTTER)).text_size(px(SMALL)).text_color(t.ink2).children(marks))
            .into_any_element()
    }

    fn by_month(&self, stats: &Rc<Stats>, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        if stats.year() == 0 {
            let words = "Nothing yet. Each month gets a bar here, from the first cleanup on.";
            return div().flex().flex_col().gap(px(4.)).child(heading("year", "Removed in a year")).child(say("month", words).text_color(t.ink2));
        }
        let most = stats.months.iter().map(|m| m.removed.iter().sum::<u64>()).max().unwrap_or(0).max(1);
        let picked = self.month.unwrap_or(stats.months.len().saturating_sub(1));
        let text = |m: &Month| {
            let all: u64 = m.removed.iter().sum();
            let parts: Vec<String> = m.removed.iter().zip(group_names()).filter(|(n, _)| **n > 0).map(|(n, name)| format!("{} {name}", size(*n))).collect();
            if all == 0 { format!("{}: nothing.", m.label) } else { format!("{}: {}. {}.", m.label, size(all), parts.join(", ")) }
        };
        let bars = stats.months.iter().enumerate().map(|(i, m)| {
            let hover = t.hover;
            div()
                .id(("month", i))
                .role(Role::Image)
                .aria_label(SharedString::from(text(m)))
                .flex_1()
                .h(px(208.))
                .pb(px(6.))
                .rounded(px(8.))
                .flex()
                .flex_col()
                .items_center()
                .justify_end()
                .gap(px(2.))
                .when(i == picked, |d| d.bg(hover))
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    this.month = over.then_some(i);
                    cx.notify();
                }))
                .children([2usize, 1, 0].into_iter().filter_map(|g| {
                    let n = m.removed.get(g).copied().filter(|n| *n > 0)?;
                    Some(div().w(px(24.)).h(px((n as f32 / most as f32 * 160.).max(3.))).rounded(px(3.)).bg(t.mark(g)))
                }))
                .child(div().mt(px(6.)).text_size(px(SMALL)).child(SharedString::from(m.name.clone())))
        });
        let legend = group_names().into_iter().enumerate().map(|(g, name)| {
            let mut name = name.to_owned();
            if let Some(first) = name.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            div().flex().items_center().gap(px(7.)).child(div().size(px(12.)).rounded(px(3.)).bg(t.mark(g))).child(SharedString::from(name))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(heading("year", format!("{} removed in a year", size(stats.year()))))
            .child(say("month", stats.months.get(picked).map(text).unwrap_or_default()).text_color(t.ink2))
            .child(div().mt(px(8.)).flex().children(bars))
            .child(div().mt(px(8.)).flex().gap(px(20.)).text_size(px(SMALL)).text_color(t.ink2).children(legend))
    }

    /// Where the space went since a while ago, folder by folder. Each opens in the long list.
    fn what_grew(&self, stats: &Stats, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let ago = ["yesterday", "a week ago", "a month ago"].get(self.back).copied().unwrap_or_default();
        let grew = stats.grew.get(self.back).and_then(Option::as_ref);
        let title = match grew {
            Some(g) if g.more > 0 => format!("{} more than {ago}", size(g.more)),
            Some(_) => format!("Nothing grew since {ago}"),
            None => "What grew".into(),
        };
        let words = match grew {
            None => "Byebytes needs two scans to compare.".into(),
            Some(Grew { from, lost: Some(lost), more, .. }) if lost > more => {
                format!("Since {}, your disk lost {}. The rest is in files Byebytes does not look at.", long_day(*from), size(*lost))
            }
            Some(g) if g.all > g.folders.len() => format!("Since {}, in {}. These grew the most.", long_day(g.from), many(g.all as u64, "folder")),
            Some(g) => format!("Since {}.", long_day(g.from)),
        };
        let this = cx.entity().downgrade();
        let rows = grew.into_iter().flat_map(|g| &g.folders).enumerate().map(|(i, (folder, kind, group, more))| {
            let at = self.model.rows.iter().position(|r| r.path == *folder);
            let shown = short(folder, &self.env.home);
            let hover = t.hover;
            control(("grew", i), Role::Button, format!("{shown}, {kind}, {} more", exact(*more)), t)
                .flex()
                .items_center()
                .gap(px(12.))
                .min_h(px(38.))
                .border_t_1()
                .border_color(t.line)
                .when(at.is_some(), |d| d.cursor_pointer().hover(move |s| s.bg(hover)))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    let row = at.and_then(|r| Some((r, this.model.rows.get(r)?.kind)));
                    if let Some((row, kind)) = row {
                        this.look_inside(kind, Some(row), window, cx);
                    }
                }))
                .child(swatch(*group, t))
                .child(path(shown).flex_1())
                .child(quiet(kind.clone(), t).flex_none().max_w(gpui::relative(0.4)).truncate().text_size(px(SMALL)))
                .child(div().flex_none().w(px(80.)).text_right().child(SharedString::from(format!("+{}", exact(*more)))))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().h(px(HEAD)).flex().items_center().justify_between().gap(px(16.)).child(heading("grew", title)).child(segments(
                "back",
                "Compare with",
                &[(0usize, "Day"), (1, "Week"), (2, "Month")],
                self.back,
                t,
                move |back, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.back = back;
                        cx.notify();
                    });
                },
            )))
            .child(say("grew-how", words).text_color(t.ink2))
            .child(div().mt(px(8.)).children(rows))
    }

    fn grows_back(&self, stats: &Stats) -> impl IntoElement {
        let t = &self.theme;
        let all: u64 = stats.grows.iter().map(|g| g.2).sum();
        let most = stats.grows.first().map_or(1, |g| g.2.max(1));
        let title = if all == 0 { "What grows back".into() } else { format!("{} grows back every day", size(all)) };
        let words = if all == 0 { "Byebytes needs a day of scans to say this." } else { "Average for each day over the last 90 days." };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().h(px(HEAD)).flex().items_center().child(heading("grows", title)))
            .child(say("grows-how", words).text_color(t.ink2))
            .child(div().mt(px(8.)).flex().flex_col().gap(px(12.)).children(stats.grows.iter().take(6).enumerate().map(|(i, (name, group, bytes))| {
                div()
                    .id(("grow", i))
                    .role(Role::Label)
                    .aria_label(SharedString::from(format!("{name}, {} a day", exact(*bytes))))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(div().flex_none().w(px(184.)).truncate().child(SharedString::from(name.clone())))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().h(px(15.)).rounded(px(4.)).bg(t.mark(*group)).w(gpui::relative((*bytes as f32 / most as f32).max(0.01)))),
                    )
                    .child(div().flex_none().w(px(66.)).text_right().child(exact(*bytes)))
            })))
    }

    fn records(&self, stats: &Stats) -> impl IntoElement {
        let t = &self.theme;
        let r = &stats.records;
        let mut all: Vec<(&'static str, String, String)> = vec![];
        if let Some((path, frees, when)) = &r.biggest {
            all.push(("Biggest folder ever removed", format!("{}, on {}", short(path, &self.env.home), long_day(*when)), exact(*frees)));
        }
        if let Some((files, folders, when)) = r.most_files {
            all.push(("Most files in one cleanup", format!("From {}, on {}", many(folders, "folder"), long_day(when)), count(files)));
        }
        if let Some((path, times)) = &r.repeat {
            all.push(("Always comes back", short(path, &self.env.home), many(*times, "time")));
        }
        if stats.totals.cleanups > 0 {
            all.push((
                "Everything so far",
                format!("{} in {}", many(stats.totals.removed, "folder"), many(stats.totals.cleanups, "cleanup")),
                size(stats.totals.freed),
            ));
        }
        let none = all.is_empty();
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(heading("records", "Records"))
            .when(none, |d| d.child(say("no-records", "The first cleanup sets them all.").text_color(t.ink2)))
            .child(div().children(all.into_iter().enumerate().map(|(i, (name, words, value))| {
                line(t)
                    .id(("record", i))
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(format!("{name}: {value}. {words}")))
                    .gap(px(16.))
                    .py(px(8.))
                    .child(div().flex_1().min_w_0().child(strong(name)).child(quiet(words, t).text_size(px(SMALL)).truncate()))
                    .child(div().flex_none().text_size(px(HEADING)).font_weight(FontWeight::SEMIBOLD).child(SharedString::from(value)))
            })))
    }

    fn ask_yourself(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let file = self.env.file();
        let answer: AnyElement = match &self.answer {
            None => div().into_any_element(),
            Some(Err(why)) => say("answer-problem", why.clone()).text_color(t.amber_text).into_any_element(),
            Some(Ok(table)) => {
                let columns = widths(&table.columns, &table.rows);
                let home = self.env.home.display().to_string();
                let row = |cells: &[String]| {
                    div().flex().gap(px(20.)).children(cells.iter().zip(&columns).map(|(cell, (wide, is_number))| {
                        let cell = path(if cell.starts_with(&home) { short(std::path::Path::new(cell), &self.env.home) } else { cell.clone() });
                        let cell = if let Some(wide) = wide { cell.flex_none().w(px(*wide)) } else { cell.flex_1() };
                        cell.when(*is_number, |d| d.text_right())
                    }))
                };
                let empty = table.rows.is_empty();
                div()
                    .id("answer")
                    .role(Role::List)
                    .aria_label("Answer")
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .child(row(&table.columns).pb(px(4.)).text_color(t.ink2))
                    .children(table.rows.iter().map(|r| row(r).border_t_1().border_color(t.line).py(px(3.))))
                    .when(empty, |d| d.child(quiet("No rows.", t)))
                    .when(table.more, |d| d.child(quiet("There is more. Add a LIMIT, or ask for less.", t)))
                    .into_any_element()
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(heading("ask", "Ask the history yourself").flex_1())
                    .child(button("export", "Export CSV", Look::Small, true, t, on(cx, |this, _, cx| this.export(cx))))
                    .child(button("open-db", "Show history.db", Look::Small, true, t, on(cx, move |_, _, cx| cx.reveal_path(&file)))),
            )
            .child(say_code("ask-how", "In SQL, from the tables `removed`, `found` and `free_space`. Nothing you type can change them.", t.ink2))
            .child(div().flex().flex_wrap().gap(px(8.)).children(QUESTIONS.into_iter().enumerate().map(|(i, (name, question))| {
                button(("ready", i), name, Look::Small, true, t, {
                    on(cx, move |this, _, cx| {
                        this.question.update(cx, |input, cx| input.set(question, cx));
                        this.ask_history(cx);
                    })
                })
            })))
            .child(div().flex().gap(px(10.)).child(div().flex_1().min_w_0().child(self.question.clone())).child(button(
                "ask-now",
                "Ask",
                Look::Solid,
                true,
                t,
                on(cx, |this, _, cx| this.ask_history(cx)),
            )))
            .child(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_as_wide_as_what_is_in_them() {
        let row = |a: &str, b: &str| vec![a.to_owned(), b.to_owned()];
        let long = "/home/me/code/a-very-long-name/target";
        let got = widths(&row("path", "gb"), &[row(long, "11.2"), row("/b", "")]);
        assert_eq!((got[0].0.is_none(), got[0].1, got[1].0.is_some(), got[1].1), (true, false, true, true));
        assert!(!widths(&row("path", "gb"), &[])[1].1, "no rows, no numbers");
    }

    #[test]
    fn scales_are_round_and_short() {
        const GB: u64 = 1_000_000_000;
        for (most, want) in [(246, (250, 100)), (31, (40, 10)), (4, (4, 1)), (0, (1, 1)), (3900, (4000, 1000))] {
            let (top, step) = scale(most * GB);
            assert!(top >= most * GB && top.is_multiple_of(step) && top / step <= 4, "{most}: {top} {step}, not {want:?}");
        }
        assert_eq!(scale(31 * GB), (40 * GB, 10 * GB));
        assert!(scale(u64::MAX / 8).0 > 0);
    }
}
