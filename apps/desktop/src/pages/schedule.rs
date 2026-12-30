//! Schedule: how often Byebytes cleans by itself, and what it may take.

use super::{page, quiet, small_heading, strong};
use crate::{
    control::control,
    fade,
    model::Model,
    parts::{Look, Tick, button, check, heading, headline, link, say, say_code, segments},
    shell::{Page, Pending, Shell, on},
    stats::Stats,
    theme::{LEAD, SMALL, TITLE},
    words::size,
};
use bb_engine::bb_store::{Every, Settings, next_cleanup};
use bb_rules::Group;
use gpui::{Context, FontWeight, IntoElement, Role, SharedString, Toggled, div, prelude::*, px};
use jiff::{Timestamp, ToSpan, ZonedDateTime};

const GB: u64 = 1_000_000_000;

/// Five weeks from this Monday: each day, and what a cleanup on it would remove.
fn weeks(now: &ZonedDateTime, settings: &Settings, skipped: Option<u64>, ready: u64, a_day: u64) -> Vec<(ZonedDateTime, Option<u64>)> {
    let back = i64::from(now.weekday().to_monday_zero_offset());
    let Ok(monday) = now.start_of_day().and_then(|d| d.checked_sub(back.days())) else { return vec![] };
    let seconds = |t: &ZonedDateTime| u64::try_from(t.timestamp().as_second()).unwrap_or(0);
    let next = |time: u64| next_cleanup(settings, skipped, time, now.time_zone()).and_then(|t| Timestamp::from_second(i64::try_from(t).ok()?).ok());
    let mut due = next(seconds(now)).map(|t| t.to_zoned_datetime(now.time_zone().clone()));
    let (mut waiting, mut days) = (ready, vec![]);
    for i in 0..35i64 {
        let Ok(day) = monday.checked_add(i.days()) else { break };
        if i > back {
            waiting += a_day;
        }
        let today = due.take_if(|d| d.date() == day.date());
        days.push((day, today.is_some().then_some(waiting)));
        if let Some(done) = today {
            waiting = 0;
            due = next(seconds(&done)).map(|t| t.to_zoned_datetime(now.time_zone().clone()));
        }
    }
    days
}

/// What a scheduled cleanup may take now, and how fast that grows.
fn expected(model: &Model, stats: Option<&Stats>, settings: &Settings) -> (u64, u64) {
    let may = |group: usize| group == 0 || group == 1 && settings.downloads;
    let kinds = model.kinds.iter().filter(|k| match k.group {
        Group::Rebuild => true,
        Group::Download => settings.downloads,
        _ => false,
    });
    let kinds = kinds.filter(|k| !k.tool_only && !k.rules.iter().any(|r| settings.ask.contains(r)));
    let ready = kinds.flat_map(|k| model.rows.get(k.rows.clone()).unwrap_or_default()).filter(|r| r.fate == crate::model::Fate::Free && !r.recent);
    (ready.map(|r| r.frees).sum(), stats.map_or(0, |s| s.grows.iter().filter(|g| may(g.1)).map(|g| g.2).sum()))
}

/// Where the icon of the background part is.
const BAR: &str = if cfg!(target_os = "macos") { "menu bar" } else { "tray" };

impl Shell {
    pub fn schedule_page(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let s = &self.known.settings;
        let at = format!("at {:02}:00.", s.hour);
        let is_off = self.agent == Some(false);
        let when = match s.clean {
            Every::Day => "every day",
            Every::Week => "every Sunday",
            Every::Month => "on the last Sunday of the month",
            Every::Off => "",
        };
        let turn_on = format!("Byebytes is not running in the background, so it has no icon in the {BAR}. Turn it on, and it cleans {when} {at}");
        let (title, words) = match s.clean {
            // The plan below is only a plan, so it cannot be the headline.
            _ if is_off && s.clean != Every::Off => (vec!["Nothing runs".into(), "by itself yet.".into()], turn_on.as_str()),
            Every::Day => (vec!["Every day".into(), at], "For small disks and busy build folders."),
            Every::Week => (vec!["Every Sunday".into(), at], "A good fit for most people. It runs quietly and tells you what it removed."),
            Every::Month => (vec!["Last Sunday".into(), at], "Once a month, for disks with room to spare."),
            Every::Off => (vec!["Only when".into(), "you ask.".into()], "Nothing is removed by itself. You still get a hint when a lot has built up."),
        };
        let left = div()
            .flex_none()
            .w(px(372.))
            .flex()
            .flex_col()
            .gap(px(26.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(headline("title", &title, TITLE, t))
                    .child(say("sub", words.to_owned()).text_size(px(LEAD)).text_color(t.ink2))
                    .when(is_off && s.clean != Every::Off, |d| {
                        let turn = on(cx, |this, _, cx| this.agent_command("on", cx));
                        let label = if self.pending == Some(Pending::Agent { on: true }) { "Turning it on" } else { "Turn it on" };
                        d.child(button("agent-on", label, Look::Main, self.pending.is_none(), t, turn).mt(px(6.)))
                    }),
            )
            .when(is_off && s.clean == Every::Off, |d| d.child(self.needs_agent(cx)))
            .child(self.how_often(cx))
            .child(self.what_it_may(cx))
            .child(self.when_it_runs(cx))
            .child(self.hints(cx));
        page("schedule-page", cx)
            .child(div().max_w(px(1400.)).mx_auto().flex().items_start().gap(px(44.)).child(left).child(div().flex_1().min_w_0().child(self.calendar())))
    }

    fn needs_agent(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        div()
            .p(px(14.))
            .rounded(px(12.))
            .bg(t.raise)
            .border_1()
            .border_color(t.mark(2))
            .flex()
            .items_center()
            .gap(px(14.))
            .child(
                say(
                    "agent-off",
                    format!("Run it in the background for an icon in the {BAR} and a warning before the disk is full. It removes nothing by itself."),
                )
                .flex_1()
                .min_w_0()
                .text_size(px(SMALL)),
            )
            .child({
                let label = if self.pending == Some(Pending::Agent { on: true }) { "Turning it on" } else { "Turn it on" };
                button("agent-on", label, Look::Small, self.pending.is_none(), t, on(cx, |this, _, cx| this.agent_command("on", cx)))
            })
    }

    fn how_often(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let cards = [
            (Every::Day, "Daily", "Every day"),
            (Every::Week, "Weekly", "Sundays"),
            (Every::Month, "Monthly", "Last Sunday"),
            (Every::Off, "Off", "Only by hand"),
        ];
        let card = |(i, (every, name, when)): (usize, (Every, &'static str, &'static str))| {
            let now = self.known.settings.clean == every;
            control(("every", i), Role::RadioButton, format!("{name}, {when}"), t)
                .aria_toggled(if now { Toggled::True } else { Toggled::False })
                .w(px(182.))
                .p(px(13.))
                .rounded(px(12.))
                .border_1()
                .border_color(if now { t.mark(0) } else { t.free })
                .when(now, |d| d.bg(t.selected))
                .when(!now, |d| d.child(fade::hover(t.hover, 11.)))
                .cursor_pointer()
                .on_click(on(cx, move |this, _, cx| this.change_settings(|s| s.clean = every, cx)))
                .child(div().flex().items_center().gap(px(8.)).child(super::inside::radio(now, t)).child(strong(name)))
                .child(quiet(when, t).text_size(px(SMALL)))
        };
        div().flex().flex_col().gap(px(8.)).child(small_heading("How often")).child(
            div()
                .id("how-often")
                .role(Role::RadioGroup)
                .aria_label("How often")
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .children(cards.into_iter().enumerate().map(card)),
        )
    }

    fn option(&self, id: &'static str, text: &'static str, now: bool, cx: &Context<Self>, flip: impl Fn(&mut Settings) + Clone + 'static) -> gpui::Div {
        let t = &self.theme;
        let click = on(cx, move |this, _, cx| {
            let flip = flip.clone();
            this.change_settings(flip, cx);
        });
        div()
            .flex()
            .items_start()
            .gap(px(10.))
            .py(px(4.))
            .child(check(id, text.replace('`', ""), if now { Tick::On } else { Tick::Off }, t.mark(0), t, click).mt(px(3.)))
            .child(say_code(SharedString::from(format!("{id}-words")), text, t.ink).flex_1().min_w_0())
    }

    fn what_it_may(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let s = &self.known.settings;
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(small_heading("What it may clean by itself"))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .py(px(4.))
                    .child(div().mt(px(3.)).opacity(0.5).child(crate::parts::tick_box(Tick::On, t.mark(0), t)))
                    .child(say_code("rebuilds", "Rebuilds itself, like `target` and `.next`", t.ink).flex_1().min_w_0()),
            )
            .child(self.option("downloads", "Downloads again, like `node_modules` and package caches", s.downloads, cx, |s| s.downloads = !s.downloads))
            .child(say("asks", "Kinds set to Ask, worktrees, emulators and AI models are never cleaned on a schedule.").text_size(px(SMALL)).text_color(t.ink2))
    }

    fn when_it_runs(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let s = &self.known.settings;
        let (one, two) = (cx.entity().downgrade(), cx.entity().downgrade());
        let row = |text: &'static str| div().flex().items_center().justify_between().gap(px(12.)).py(px(3.)).child(text);
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(small_heading("When it runs"))
            .child(row("After").child(segments(
                "hour",
                "The hour it is due",
                &[(3u8, "03:00"), (9, "09:00"), (13, "13:00"), (18, "18:00")],
                s.hour,
                t,
                move |hour, _, cx| {
                    let _ = one.update(cx, |this, cx| this.change_settings(|s| s.hour = hour, cx));
                },
            )))
            .child(row("Or if less is free than").child(segments(
                "free",
                "Clean when less than this is free",
                &[(None, "Off"), (Some(20 * GB), "20"), (Some(40 * GB), "40"), (Some(80 * GB), "80 GB")],
                s.keep_free,
                t,
                move |goal, _, cx| {
                    let _ = two.update(cx, |this, cx| this.change_settings(|s| s.keep_free = goal, cx));
                },
            )))
            .child(
                say("waits", "It waits until the computer is plugged in and idle, and skips everything you keep and anything that is in use.")
                    .text_size(px(SMALL))
                    .text_color(t.ink2),
            )
            .child(div().flex().child(link("to-keep", "See what you keep", t, on(cx, |this, _, cx| this.go(Page::Keep, cx)))))
    }

    fn hints(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let s = &self.known.settings;
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(small_heading("Tell me"))
            .child(self.option("low", "When the disk is almost full", s.warn_low, cx, |s| s.warn_low = !s.warn_low))
            .child(self.option("dropping", "When free space drops fast", s.warn_dropping, cx, |s| s.warn_dropping = !s.warn_dropping))
            .child(
                self.option("built-up", "When a lot can be cleaned safely, at most once a week", s.warn_built_up, cx, |s| s.warn_built_up = !s.warn_built_up),
            )
            .child(self.option("updates", "When a newer version is out", s.updates, cx, |s| s.updates = !s.updates))
            .child(say("limit", "At most one message a day, unless the disk is almost full.").text_size(px(SMALL)).text_color(t.ink2))
            .child(div().pt(px(10.)).child(small_heading("Newer versions")))
            .child(self.option("install", "Install them by itself, once a day", s.install && s.updates, cx, |s| {
                // It can only install what it looks for.
                (s.install, s.updates) = if s.install && s.updates { (false, s.updates) } else { (true, true) };
            }))
            .child(say("install-how", "Rules that a newer version brings still wait until you allow them.").text_size(px(SMALL)).text_color(t.ink2))
            .when(self.agent == Some(true), |d| {
                let label = if self.pending == Some(Pending::Agent { on: false }) { "Stopping" } else { "Stop running in the background" };
                d.child(
                    div()
                        .flex()
                        .pt(px(8.))
                        .child(button("agent-off", label, Look::Small, self.pending.is_none(), t, { on(cx, |this, _, cx| this.agent_command("off", cx)) })),
                )
            })
    }

    fn calendar(&self) -> impl IntoElement {
        let t = &self.theme;
        let is_off = self.agent == Some(false);
        let today = ZonedDateTime::now();
        let (ready, a_day) = expected(&self.model, self.stats.as_deref(), &self.known.settings);
        let days = weeks(&today, &self.known.settings, self.known.skipped, ready, a_day);
        let names =
            div().flex().gap(px(6.)).children(["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].map(|d| quiet(d, t).flex_1().pl(px(9.)).text_size(px(SMALL))));
        let rows = days.chunks(7).enumerate().map(|(w, week)| {
            div().flex().gap(px(6.)).children(week.iter().enumerate().map(|(d, (day, due))| {
                let is_today = day.date() == today.date();
                let past = day.date() < today.date();
                let first = w == 0 && d == 0 || day.day() == 1;
                let number = match () {
                    () if is_today => "Today".into(),
                    () if first => day.strftime("%-d %b").to_string(),
                    () => day.day().to_string(),
                };
                let amount = due.map(|bytes| if bytes >= GB / 10 { size(bytes) } else { "Cleans".into() });
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(104.))
                    .p(px(8.))
                    .rounded(px(8.))
                    .relative()
                    // Every day has an edge, seen or not, so the words are in the same place in all.
                    .border_1()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .text_size(px(SMALL))
                    .map(|c| match &amount {
                        Some(_) if is_off => c.border_color(t.mark(0)),
                        Some(_) => c.border_color(gpui::transparent_black()).bg(t.main_button()).text_color(t.on_button),
                        None => c.border_color(t.line),
                    })
                    .when(is_today, |c| c.child(div().absolute().inset(px(-1.)).rounded(px(8.)).border_2().border_color(t.ink)))
                    .when(past, |c| c.text_color(t.ink2))
                    .child(div().font_weight(FontWeight::MEDIUM).child(SharedString::from(number)))
                    .children(amount.map(|a| strong(a).text_size(px(LEAD)).truncate()))
            }))
        });
        let words = match (self.known.settings.clean, a_day) {
            (Every::Off, _) => "Choose how often on the left, and the days show up here.",
            _ if is_off => "This is the plan. It starts once Byebytes runs in the background.",
            (_, 0) => "Amounts are what could go today. They get better once Byebytes has seen a few days.",
            _ => "Amounts are estimates, from how fast your files grew back over the last 90 days.",
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(heading("weeks", "The next five weeks"))
            .child(names)
            .child(div().id("calendar").role(Role::Image).aria_label("Calendar of the next cleanups").flex().flex_col().gap(px(6.)).children(rows))
            .child(say("weeks-how", words).mt(px(4.)).text_size(px(SMALL)).text_color(t.ink2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn due(every: Every, now: &str) -> Vec<(String, u64)> {
        due_without(None, every, now)
    }

    fn due_without(skipped: Option<u64>, every: Every, now: &str) -> Vec<(String, u64)> {
        let today: ZonedDateTime = now.parse().unwrap();
        let settings = Settings { clean: every, hour: 9, ..Settings::default() };
        let days = weeks(&today, &settings, skipped, 10, 1);
        assert_eq!(days.len(), 35);
        assert_eq!(days[0].0.weekday(), jiff::civil::Weekday::Monday);
        days.into_iter().filter_map(|(d, due)| due.map(|b| (d.strftime("%m-%d").to_string(), b))).collect()
    }

    #[test]
    fn cleanups_fall_on_the_right_days() {
        let now = "2026-12-29T17:00:00+05:30[Asia/Kolkata]";
        let weekly = due(Every::Week, now);
        assert_eq!(weekly, [("01-03", 15), ("01-10", 7), ("01-17", 7), ("01-24", 7), ("01-31", 7)].map(|(d, b)| (d.to_owned(), b)));
        // Skipping this Sunday leaves more for the next.
        let sunday: ZonedDateTime = "2027-01-03T09:00:00+05:30[Asia/Kolkata]".parse().unwrap();
        assert_eq!(due_without(Some(sunday.timestamp().as_second() as u64), Every::Week, now)[0], ("01-10".to_owned(), 22));
        assert_eq!(due(Every::Month, now), [("01-31".to_owned(), 43)]);
        // Nine o'clock is over, so today is not one of them.
        assert_eq!(due(Every::Day, now).len(), 33);
        assert_eq!(due(Every::Day, "2026-12-29T07:00:00+05:30[Asia/Kolkata]").len(), 34);
        assert!(due(Every::Off, now).is_empty());
        // Clocks change on this Sunday.
        assert_eq!(due(Every::Week, "2026-10-21T12:00:00+02:00[Europe/Berlin]").len(), 5);
    }
}
