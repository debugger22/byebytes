//! What someone may want to know after a while: a newer version, or rules that an update brought.
//! Nothing here needs an answer, so it is one quiet line, and only when there is something to say.

use crate::{
    parts::{link, say},
    shell::{Page, Shell, Updating, on},
};
use gpui::{Context, IntoElement, div, prelude::*, px};

/// "Rails caches", "Rails caches and Zig caches", or "Rails caches and 3 more kinds".
fn names(all: &[&str]) -> String {
    match all {
        [] => String::new(),
        [one] => (*one).into(),
        [one, two] => format!("{one} and {two}"),
        [one, more @ ..] => format!("{one} and {} more kinds", more.len()),
    }
}

impl Shell {
    pub fn news(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let t = &self.theme;
        // Only what is really on this computer. The rest can wait until it is.
        let waits = self.model.kinds.iter().filter(|k| k.rules.iter().any(|r| self.known.waiting.contains(r)));
        let mut waits: Vec<&str> = waits.map(|k| k.name.as_str()).collect();
        // The same kind can be in two groups, side by side after sorting by name.
        waits.sort_unstable();
        waits.dedup();
        if self.known.newer.is_none() && waits.is_empty() {
            return None;
        }
        let row = || div().flex().flex_wrap().items_center().gap_x(px(10.));
        let newer = self.known.newer.clone().map(|version| {
            let page = bb_store::page(&version);
            let see = |words: &'static str| link("newer-page", words, t, on(cx, move |_, _, cx| cx.open_url(&page)));
            match &self.updating {
                None => row()
                    .child(say("newer", format!("Byebytes {version} is out.")))
                    .child(link("newer-get", "Update now", t, on(cx, |this, _, cx| this.install_update(cx))))
                    .child(see("See what is new")),
                Some(Updating::Running) => row().child(say("newer", format!("Getting Byebytes {version}. This takes a moment."))),
                // The programs changed, and this window is still the old one.
                Some(Updating::Installed) => row()
                    .child(say("newer", format!("Byebytes {version} is installed.")))
                    .child(link("newer-open", "Open the new version", t, on(cx, |_, _, cx| crate::start::restart(cx))))
                    .child(see("See what is new")),
                Some(Updating::Failed(why)) => {
                    row().child(say("newer", format!("Byebytes {version} is out, and could not install itself: {why}."))).child(see("Get it here"))
                }
            }
        });
        let waiting = (!waits.is_empty()).then(|| {
            let text = format!("New since the last version: {}. Nothing there is cleaned by itself until you allow it.", names(&waits));
            row().child(say("waiting", text)).child(link("decide", "Decide", t, on(cx, |this, _, cx| this.go(Page::Keep, cx))))
        });
        Some(div().id("news").text_color(t.ink2).flex().flex_col().gap(px(4.)).pb(px(18.)).max_w(px(1400.)).mx_auto().children(newer).children(waiting))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_stay_short() {
        for (all, want) in [(&["A"][..], "A"), (&["A", "B"], "A and B"), (&["A", "B", "C", "D"], "A and 3 more kinds")] {
            assert_eq!(super::names(all), want);
        }
    }
}
