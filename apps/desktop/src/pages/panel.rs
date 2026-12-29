//! The small panel under the icon in the menu bar or tray.

use super::{line, quiet, strong};
use crate::{
    map::Focus,
    parts::{Look, button, headline, link, say},
    shell::{Phase, Shell, on},
    stats::long_day,
    theme::SMALL,
    words::size,
};
use bb_engine::bb_store::{Every, next_cleanup, now};
use gpui::{App, Context, IntoElement, Role, div, prelude::*, px};
use jiff::{Timestamp, tz::TimeZone};

/// `Sunday at 09:00`, or with the date when it is further away.
fn when(time: u64) -> String {
    let form = if time.saturating_sub(now()) < 6 * 86_400 { "%A at %H:%M" } else { "%A, %-d %B at %H:%M" };
    let time = i64::try_from(time).ok().and_then(|t| Timestamp::from_second(t).ok()).unwrap_or_default();
    time.to_zoned_datetime(TimeZone::system()).strftime(form).to_string()
}

impl Shell {
    pub fn panel_page(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let (free, going) = (self.disk.0, self.model.sum.going);
        let words = match &self.phase {
            _ if !self.loaded => String::new(),
            _ if self.looking.is_some() => "Looking for things to clean.".into(),
            Phase::Ready if going == 0 => "There is nothing to clean.".into(),
            Phase::Ready => format!("{} can go. Nothing you wrote is in it.", size(going)),
            Phase::Cleaning(done) => format!("{} removed so far.", size(done.removed + done.held)),
            Phase::Done(done) => format!("{} removed. Everything you wrote is still here.", size(done.removed)),
        };
        let settings = &self.known.settings;
        let next = next_cleanup(settings, self.known.skipped, now(), &TimeZone::system());
        let row = || line(t).justify_between().gap(px(12.)).min_h(px(58.));
        let two = |id: &'static str, title: &'static str, text: String| {
            let label = format!("{title}: {text}");
            div()
                .id(id)
                .role(Role::Label)
                .aria_label(label)
                .flex_1()
                .min_w_0()
                .line_height(px(20.))
                .child(strong(title))
                .child(quiet(text, t).text_size(px(SMALL)))
        };
        let next = match next {
            Some(due) => row().child(two("next", "Next cleanup", when(due))).child(button("skip", "Skip this one", Look::Small, !self.is_busy(), t, {
                on(cx, move |this, _, cx| this.change(move |store| store.set_mark("skip", due), true, cx))
            })),
            None => row().child(two("next", "Next cleanup", "Only when you ask".into())).child(button(
                "set-up",
                "Set it up",
                Look::Small,
                true,
                t,
                open(Some("schedule")),
            )),
        };
        let last = self.known.last.map(|c| row().child(two("last", "Last cleanup", format!("{}, {}", long_day(c.time), size(c.freed)))));
        div()
            .size_full()
            .px(px(20.))
            .pt(px(22.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .child(headline("free", &[format!("{} free", size(free))], 40., t))
            .child(say("words", words).h(px(22.)).mt(px(4.)).text_color(t.ink2))
            .child(div().mt(px(14.)).child(self.map.draw(self.theme, Focus::default(), false, self.place.clone(), self.lights.clone())))
            .child(self.clean_button(cx).mt(px(14.)).w_full().h(px(40.)))
            .child(div().flex_1())
            .child(next)
            .children(last)
            .child(row().min_h(px(44.)).child(link("open", "Open Byebytes", t, open(None))).child(link(
                "settings",
                if settings.clean == Every::Off { "Schedule" } else { "Settings" },
                t,
                open(Some("schedule")),
            )))
    }
}

/// Open the big window, and close this one.
fn open(page: Option<&'static str>) -> crate::parts::Click {
    Box::new(move |_, _, cx: &mut App| {
        if let Ok(own) = std::env::current_exe() {
            let _ = std::process::Command::new(own).args(page).spawn();
        }
        cx.quit();
    })
}
