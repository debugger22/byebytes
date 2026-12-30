//! Clean up: how much can go, what it is, and where it sits on the disk.

use super::{line, page, quiet, small_heading};
use crate::{
    control::{Control, control},
    fade,
    map::{Focus, SHAPE, State, group_number, strip},
    model::{Fate, From, Kind, Row},
    parts::{Look, Tick, button, check, heading, headline, link, mono, path, say, say_code, swatch},
    shell::{Aim, Done, Pending, Phase, Shell, Topic, Waking, on},
    theme::{HEADING, HUGE, LEAD, SMALL, gradient, mix},
    words::{ago, exact, many, size},
};
use bb_engine::bb_store::{Keep, Until, now};
use bb_rules::Group;
use gpui::{AnyElement, Context, FontWeight, IntoElement, KeyDownEvent, MouseMoveEvent, Role, SharedString, Toggled, Window, div, prelude::*, px, relative};

const GROUPS: [&str; 3] = ["Rebuilds itself", "Downloads again", "Look first"];

/// What to expect, in one sentence, for the kinds most people have. The rest say what brings them back.
/// What stands between backticks is code.
pub fn how(kind: &Kind) -> String {
    let known = match kind.rules.first().map(String::as_str).unwrap_or_default() {
        "rust-target" | "rust-shared-target" => "Comes back the next time you run `cargo build`. That first build is slow.",
        "node-modules" => "Installing brings them back from the lockfile.",
        "worktree" => "Nothing in them is missing from Git. They are held for 7 days first, so you can put them back.",
        "simulator-devices" => "Remove these in Xcode, or with `xcrun simctl delete unavailable`.",
        "android-emulators" => "Remove these in Android Studio, in the Device Manager.",
        _ => "",
    };
    if !known.is_empty() {
        return known.into();
    }
    let back = kind.back.trim_end_matches('.');
    match kind.group {
        Group::Report => "Only its size is shown. Byebytes never removes it.".into(),
        _ if kind.tool_only => "Only the tool that made it can remove it safely.".into(),
        Group::Look => format!("Held for 7 days first, so you can put it back. After that: {back}."),
        _ => format!("To get it back: {back}."),
    }
}

/// A Mac keeps deleted files in its own snapshots for a while, and the free space does not go up until
/// they are gone. Without a word about that, it looks as if nothing was cleaned.
fn is_late(done: &Done, free: u64) -> bool {
    const ENOUGH: u64 = 2_000_000_000;
    cfg!(target_os = "macos") && done.removed >= ENOUGH && free < done.free_before.saturating_add(done.removed / 2)
}

/// How many folders fit below the map, so a large window is not half empty.
fn fit(window: &Window) -> usize {
    let (wide, high) = (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height));
    let map = ((wide - 56.).min(1400.) - 380.) / SHAPE;
    // Everything else on the right: the header, the edges, what is said about the map, the disk, the heading and the link.
    let left = high - map - 54. - 60. - 215.;
    ((left / 42.) as usize).clamp(3, 9)
}

impl Shell {
    fn words(&self) -> (Vec<String>, String) {
        let (free, going) = (self.disk.0, &self.model.sum);
        let space = size(free);
        match &self.phase {
            Phase::Ready if !self.loaded => (vec![space, "free.".into()], String::new()),
            Phase::Ready if self.scanned.is_none() && self.looking.is_some() => {
                let so_far = match self.looking {
                    Some(l) if l.step == bb_scan::Step::Finding => format!("{} so far.", many(l.folders, "folder")),
                    Some(l) if l.step == bb_scan::Step::Measuring => format!("Measuring what it found: {} so far.", many(l.files, "file")),
                    _ => "Checking with Git what is safe to remove.".into(),
                };
                (vec!["Looking".into(), "around.".into()], format!("{so_far} {space} free now."))
            }
            Phase::Ready if self.model.rows.is_empty() => (vec!["All".into(), "clean.".into()], format!("{space} free, and nothing to remove.")),
            Phase::Ready if going.going == 0 => (vec!["0 GB".into(), "can go.".into()], format!("{space} free now. Tick something below to get more.")),
            Phase::Ready => {
                let soon = size(free + going.going - going.held_first);
                let later = if going.held_first > 0 { format!(" {} more follows after 7 days on hold.", size(going.held_first)) } else { String::new() };
                // A few megabytes do not change what a large disk says.
                let then = if soon == space { String::new() } else { format!(", {soon} after") };
                (vec![size(going.going), "can go.".into()], format!("{space} free now{then}.{later}"))
            }
            Phase::Cleaning(done) => (vec![space, "free.".into()], format!("{} removed so far.", size(done.removed + done.held))),
            Phase::Done(done) => {
                let held = if done.held > 0 { format!(" {} is on hold for 7 days.", size(done.held)) } else { String::new() };
                let left = if done.left.is_empty() { String::new() } else { format!(" {} stayed where they were.", many(done.left.len() as u64, "place")) };
                let late = if is_late(done, free) { " macOS may hold on to some of it in a snapshot, for up to a day." } else { "" };
                // What a person did comes first. With everything on hold, nothing is gone yet.
                let title =
                    if done.removed == 0 && done.held > 0 { vec![size(done.held), "on hold.".into()] } else { vec![size(done.removed), "removed.".into()] };
                (title, format!("{space} free now.{held}{left}{late} Everything you wrote is still here."))
            }
        }
    }

    pub fn clean_button(&self, cx: &Context<Self>) -> Control {
        let t = &self.theme;
        match self.phase {
            // Nothing to clean, so the only thing left to do is to look.
            Phase::Ready if self.model.rows.is_empty() => {
                let label = if self.looking.is_some() || !self.loaded { "Looking" } else { "Look again" };
                button("clean", label, Look::Main, label != "Looking", t, on(cx, |this, _, cx| this.look(cx)))
            }
            Phase::Ready => {
                let going = self.model.sum.going;
                let label = if going == 0 { "Nothing is ticked".into() } else { format!("Clean {}", size(going)) };
                button("clean", label, Look::Main, going > 0, t, on(cx, |this, _, cx| this.clean(cx)))
            }
            Phase::Cleaning(_) => button("clean", "Cleaning", Look::Main, false, t, on(cx, |_, _, _| {})),
            Phase::Done(_) if self.looking.is_some() => button("clean", "Looking", Look::Plain, false, t, on(cx, |_, _, _| {})).h(px(48.)),
            Phase::Done(_) => button("clean", "Look again", Look::Plain, true, t, on(cx, |this, _, cx| this.look(cx))).h(px(48.)),
        }
    }

    /// Where "Look again" was, while the scan runs: what it is doing, filled as far as it is.
    fn looking_box(&self, looking: &crate::progress::Looking, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let says = looking.says();
        div()
            .id("looking")
            .role(Role::ProgressIndicator)
            .aria_label(says.clone())
            .relative()
            .w_full()
            .h(px(52.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.free)
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .pl(px(16.))
            .pr(px(10.))
            .child(div().absolute().left_0().top_0().bottom_0().w(relative(looking.share.max(0.04))).rounded_l(px(11.)).bg(t.marks[0].opacity(if t.dark {
                0.22
            } else {
                0.3
            })))
            .child(div().relative().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(says))
            .child(button("stop-looking", "Stop", Look::Small, true, t, on(cx, |this, _, cx| this.stop_look(cx))).relative().bg(t.bg))
    }

    pub fn clean_page(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let (big, small) = self.words();
        let t = &self.theme;
        // With nothing to clean, the place of the big button is free to show how far a scan is.
        let has_room = matches!(self.phase, Phase::Done(_)) || matches!(self.phase, Phase::Ready) && self.model.rows.is_empty();
        let main = match &self.looking {
            Some(looking) if has_room => self.looking_box(looking, cx).into_any_element(),
            _ => self.clean_button(cx).w_full().h(px(52.)).into_any_element(),
        };
        let left = div()
            .flex_none()
            .w(px(340.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(div().flex().flex_col().gap(px(10.)).child(headline("big", &big, HUGE, t)).child(say("small", small).text_size(px(LEAD)).text_color(t.ink2)))
            .child(div().flex().flex_col().gap(px(8.)).child(main).when(!self.model.rows.is_empty(), |d| {
                d.child(
                    button("inside", "Look inside before you clean", Look::Plain, true, t, {
                        on(cx, |this, window, cx| {
                            let kind = if let Topic::Kind(k) = this.topic { k } else { 0 };
                            this.look_inside(kind, None, window, cx);
                        })
                    })
                    .w_full(),
                )
            }))
            .child(self.groups(cx));
        let right = div().flex_1().min_w_0().flex().flex_col().gap(px(16.)).child(self.tiles(cx)).child(self.whole_disk()).child(match self.topic {
            Topic::Kind(kind) => self.details(kind, fit(window), cx),
            Topic::Held => self.holds(cx),
            Topic::Asleep => self.sleepers(cx),
        });
        page("clean-page", cx).children(self.news(cx)).child(div().flex().items_start().gap(px(40.)).max_w(px(1400.)).mx_auto().child(left).child(right))
    }

    fn groups(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let mut all: Vec<AnyElement> = vec![];
        for (g, name) in GROUPS.iter().enumerate() {
            let kinds: Vec<(usize, &Kind)> = self.model.kinds.iter().enumerate().filter(|(_, k)| group_number(k.group) == g).collect();
            if kinds.is_empty() {
                continue;
            }
            let total: u64 = kinds.iter().map(|(_, k)| k.sum.left()).sum();
            let head = div()
                .id(("group", g))
                .role(Role::Heading)
                .aria_level(2)
                .aria_label(SharedString::from(format!("{name}, {}", size(total))))
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(8.))
                .py(px(4.))
                .font_weight(FontWeight::BOLD)
                .child(swatch(g, t))
                .child(div().flex_1().child(*name))
                .child(size(total));
            let rows = kinds.into_iter().map(|(i, kind)| self.kind_row(i, kind, cx).into_any_element());
            all.push(div().flex().flex_col().child(head).children(rows).into_any_element());
        }
        if !self.known.held.is_empty() {
            let total = self.known.held.iter().map(|h| h.what.frees).sum();
            all.push(self.topic_row("held", "On hold", size(total), Topic::Held, cx).into_any_element());
        }
        if !self.known.asleep.is_empty() {
            let projects = many(self.known.asleep.len() as u64, "project");
            all.push(self.topic_row("asleep", "Asleep", projects, Topic::Asleep, cx).into_any_element());
        }
        div().flex().flex_col().gap(px(12.)).children(all)
    }

    fn kind_row(&self, i: usize, kind: &Kind, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let sum = &kind.sum;
        let free = sum.all_count - sum.kept_count;
        let all_gone = sum.gone > 0 && sum.left() == 0;
        let state = match () {
            () if kind.tool_only || free == 0 || all_gone => Tick::Fixed,
            () if sum.going_count == 0 => Tick::Off,
            () if sum.going_count == free => Tick::On,
            () => Tick::Some,
        };
        let right = match () {
            () if free == 0 => "Kept".into(),
            () if all_gone => "Removed".into(),
            () if sum.going > 0 => size(sum.going),
            () => size(sum.left()),
        };
        let note = if sum.going_count > 0 && sum.going_count < free { format!("{} of {free}", sum.going_count) } else { String::new() };
        let label = format!("{}, {right} {note}", kind.name);
        div()
            .id(("kind", i))
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(8.))
            .rounded(px(8.))
            .relative()
            .child(fade::chosen(self.topic == Topic::Kind(i), t.hover, 8.))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| this.aim_if(*over, Aim::Kind(i), cx)))
            .child(check(("tick", i), SharedString::from(format!("Remove {}", kind.name)), state, t.mark(group_number(kind.group)), t, {
                on(cx, move |this, _, cx| this.flip_kind(i, cx))
            }))
            .child(
                control(("look", i), Role::Button, label, t)
                    .rounded(px(6.))
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(10.))
                    .py(px(4.5))
                    .cursor_pointer()
                    .on_click(on(cx, move |this, window, cx| {
                        this.topic = Topic::Kind(i);
                        this.look_inside(i, None, window, cx);
                    }))
                    .child(div().flex_1().min_w_0().truncate().child(SharedString::from(kind.name.clone())))
                    .child(quiet(note, t).text_size(px(SMALL)))
                    .child(quiet(right, t)),
            )
    }

    /// Something that is not on the map, but can come back.
    fn topic_row(&self, id: &'static str, name: &'static str, right: String, topic: Topic, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let now = self.topic == topic;
        control(id, Role::Button, format!("{name}, {right}"), t)
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(8.))
            .font_weight(FontWeight::BOLD)
            .cursor_pointer()
            .child(if now { fade::chosen(true, t.hover, 8.).into_any_element() } else { fade::hover(t.hover, 8.).into_any_element() })
            .on_click(on(cx, move |this, _, cx| {
                this.topic = topic;
                cx.notify();
            }))
            .child(div().flex_none().size(px(16.)).rounded(px(4.)).border_2().border_color(t.kept))
            .child(div().flex_1().child(name))
            .child(right)
    }

    /// A list of what could go looks like a list of what will. So the page says which is which.
    fn how_to_read(&self) -> Option<&'static str> {
        let any = self.model.sum.going > 0;
        match self.phase {
            Phase::Cleaning(_) => None,
            _ if self.model.rows.is_empty() => None,
            Phase::Ready if any => Some("Each tile is a folder. Filled ones go, outlined ones stay. Click one to change it."),
            Phase::Ready => Some("Each tile is a folder, and all of them stay. Click one to take it along."),
            Phase::Done(_) if any => Some("The rest is still on your disk. Filled tiles are ticked for the next cleanup."),
            Phase::Done(_) => Some("The rest is still on your disk, and nothing is ticked."),
        }
    }

    /// Every folder by size, and below it what the pointer is on.
    fn tiles(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let is_ready = !matches!(self.phase, Phase::Cleaning(_));
        let focus = if is_ready { Focus { only: self.hover, over: self.over } } else { Focus::default() };
        let over = focus.over.and_then(|i| self.map.tiles.get(i));
        let map = control("map", Role::ListBox, "Folders by size. The arrow keys move, Space ticks.", t)
            .w_full()
            .rounded(px(6.))
            .cursor_pointer()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let tile = this.map.tile_at(event.position, this.place.get()).and_then(|i| this.map.tiles.get(i));
                this.aim(tile.map_or(Aim::Nothing, |t| Aim::Tile(t.says.clone())), cx);
            }))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !over {
                    this.aim(Aim::Nothing, cx);
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if !event.keystroke.modifiers.modified()
                    && let Some(next) = this.map.next(this.over, &event.keystroke.key)
                {
                    this.point_at(Some(next), cx);
                    cx.stop_propagation();
                }
            }))
            .on_click(on(cx, |this, window, cx| {
                // A click does not wait until the pointer has rested.
                this.look_now(cx);
                if let Some(tile) = this.over {
                    this.flip_tile(tile, window, cx);
                }
            }))
            .child(self.map.draw(self.theme, focus, true, self.place.clone(), self.lights.clone()))
            .children(over.map(|tile| {
                let at = tile.at;
                div()
                    .id("tile")
                    .role(Role::ListBoxOption)
                    .aria_active_descendant()
                    .aria_selected(true)
                    .aria_toggled(if tile.state == State::Going { Toggled::True } else { Toggled::False })
                    .aria_label(SharedString::from(format!("{}, {}", tile.says, tile.note)))
                    .absolute()
                    .left(relative(at.x))
                    .top(relative(at.y))
                    .w(relative(at.w))
                    .h(relative(at.h))
            }));
        let says = match over {
            Some(tile) => {
                let name = if tile.is_path { path(tile.says.clone()) } else { div().child(tile.says.clone()) };
                div().child(name.flex_1().min_w_0().text_color(t.ink)).child(div().flex_none().child(tile.note.clone()))
            }
            None => div().children(self.how_to_read().map(|words| say("map-how", words))),
        };
        div()
            .flex()
            .flex_col()
            .child(self.map.draw_heads(self.theme))
            .child(div().mt(px(6.)).child(map))
            .child(says.mt(px(12.)).h(px(21.)).flex().items_center().gap(px(16.)).text_size(px(SMALL)).text_color(t.ink2))
    }

    /// Where all of that sits on the whole disk.
    fn whole_disk(&self) -> impl IntoElement {
        let t = &self.theme;
        let (free, total) = self.disk;
        let sum = &self.model.sum;
        let mut parts = vec![];
        for g in 0..GROUPS.len() {
            let kinds = self.model.kinds.iter().filter(|k| k.group != Group::Report && group_number(k.group) == g);
            let (going, left) = kinds.fold((0, 0), |(going, left), k| (going + k.sum.going, left + k.sum.left()));
            let (from, to) = t.group(g);
            let look = |alpha: f32| gradient(90., mix(from, to, 0.).opacity(alpha), mix(from, to, 1.).opacity(alpha));
            parts.extend([(going, look(1.)), (left - going, look(0.35))]);
        }
        let held: u64 = self.known.held.iter().map(|h| h.what.frees).sum();
        parts.push((sum.kept + held, t.kept.into()));
        let known: u64 = parts.iter().map(|p| p.0).sum();
        parts.push((total.saturating_sub(free + known), t.stay.into()));
        let one =
            |name: &'static str, block: gpui::Div| div().flex().items_center().gap(px(7.)).child(block.flex_none().size(px(12.)).rounded(px(4.))).child(name);
        let label = format!("The whole disk: {} ticked to go, {} kept by you, {} free", size(sum.going), size(sum.kept), size(free));
        div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(div().id("disk").role(Role::Image).aria_label(SharedString::from(label)).child(strip(parts, free, self.theme)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(20.))
                    .text_size(px(SMALL))
                    .text_color(t.ink2)
                    .child(div().flex_1().whitespace_nowrap().child("The whole disk"))
                    .child(one(if held > 0 { "Kept or on hold" } else { "Kept by you" }, div().bg(t.kept)))
                    .child(one("Your files and apps", div().bg(t.stay)))
                    .child(one("Free", div().border_1().border_color(t.free))),
            )
    }

    /// The largest folders of one kind, as many as there is room for.
    fn details(&self, i: usize, most: usize, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let Some(kind) = self.model.kinds.get(i) else { return div().into_any_element() };
        let rows: Vec<(usize, &Row)> = kind.rows.clone().take(most).filter_map(|r| self.model.rows.get(r).map(|row| (r, row))).collect();
        let total = match () {
            () if kind.sum.gone > 0 && kind.sum.left() == 0 => "Removed".into(),
            () if kind.sum.going > 0 => size(kind.sum.going),
            () => size(kind.sum.left()),
        };
        let more = if kind.rows.len() > most { format!("See all {}", kind.rows.len()) } else { "See what is inside".into() };
        div()
            .mt(px(8.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .id("topic")
                            .role(Role::Heading)
                            .aria_level(2)
                            .aria_label(SharedString::from(format!("{}, {total}", kind.name)))
                            .flex()
                            .justify_between()
                            .gap(px(16.))
                            .text_size(px(HEADING))
                            .line_height(px(30.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(SharedString::from(kind.name.clone()))
                            .child(total),
                    )
                    .child(say_code("topic-how", &how(kind), t.ink2).text_size(px(LEAD))),
            )
            .child(div().children(rows.into_iter().map(|(r, row)| self.detail_row(r, row, cx))))
            .child(div().flex().child(link("more", more, t, on(cx, move |this, window, cx| this.look_inside(i, None, window, cx)))))
            .into_any_element()
    }

    fn detail_row(&self, r: usize, row: &Row, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let state = match row.fate {
            Fate::Kept => "Kept".into(),
            Fate::Gone => "Removed".into(),
            Fate::Held => "On hold".into(),
            Fate::Free => row.when(now()),
        };
        let folder = row.path.clone();
        line(t)
            .id(("detail", r))
            .role(Role::ListItem)
            .aria_label(SharedString::from(format!("{}, {state}, {}", row.shown, exact(row.frees))))
            .gap(px(18.))
            .min_h(px(42.))
            .when(row.fate != Fate::Free, |d| d.opacity(0.72))
            .child(path(row.shown.clone()).flex_1())
            .child(quiet(state, t).flex_none().w(px(110.)))
            .child(div().flex_none().w(px(70.)).text_right().child(exact(row.frees)))
            .child(div().flex_none().w(px(62.)).flex().justify_end().when(row.fate == Fate::Free && !self.is_busy(), |d| {
                d.child(button(("keep", r), "Keep", Look::Small, true, t, on(cx, move |this, _, cx| this.keep(Keep::Path(folder.clone()), Until::Forever, cx))))
            }))
    }

    /// What can still be put back.
    fn holds(&self, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let total: u64 = self.known.held.iter().map(|h| h.what.frees).sum();
        // One at a time, and not while a cleanup moves more things here.
        let is_free = self.pending.is_none() && !self.is_busy();
        let words = "Moved out of the way, and deleted when the time is over. Their space comes back then.";
        div()
            .mt(px(8.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().flex().justify_between().child(heading("holds", "On hold")).child(heading("holds-size", size(total))))
            .child(say("holds-how", words).text_size(px(LEAD)).text_color(t.ink2))
            .child(div().children(self.known.held.iter().enumerate().map(|(i, held)| {
                let days = held.what.hold_until.map_or(0, |u| u.saturating_sub(now()).div_ceil(86_400));
                let id = held.id;
                line(t)
                    .id(("hold", i))
                    .gap(px(14.))
                    .min_h(px(46.))
                    .child({
                        let why = self.hold_problem.as_ref().filter(|(of, _)| *of == id).map(|(_, why)| why.clone());
                        let name = path(crate::words::short(&held.what.path, &self.env.home));
                        div().flex_1().min_w_0().flex().flex_col().when(why.is_some(), |d| d.py(px(8.))).child(name).children(
                            why.map(|why| say(("hold-why", i), why).role(Role::Alert).text_size(px(SMALL)).line_height(px(18.)).text_color(t.amber_text)),
                        )
                    })
                    .child(quiet(if days == 0 { "Goes today".into() } else { format!("{} left", many(days, "day")) }, t).flex_none())
                    .child(div().flex_none().w(px(70.)).text_right().child(exact(held.what.frees)))
                    .child({
                        let label = if self.pending == Some(Pending::Hold { id, put_back: true }) { "Putting back" } else { "Put back" };
                        button(("back", i), label, Look::Small, is_free, t, on(cx, move |this, _, cx| this.end_hold(id, true, cx)))
                    })
                    .child({
                        let label = if self.pending == Some(Pending::Hold { id, put_back: false }) { "Deleting" } else { "Delete now" };
                        button(("drop", i), label, Look::Small, is_free, t, on(cx, move |this, _, cx| this.end_hold(id, false, cx)))
                    })
            })))
            .into_any_element()
    }

    /// Projects that are only source now.
    fn sleepers(&self, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let total: u64 = self.known.asleep.iter().map(|a| a.freed).sum();
        let words = "Only their source is left. Waking one runs its own package manager, and your next build does the rest.";
        div()
            .mt(px(8.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().flex().justify_between().child(heading("sleepers", "Asleep")).child(heading("sleepers-size", size(total))))
            .child(say("sleepers-how", words).text_size(px(LEAD)).text_color(t.ink2))
            .child(div().children(self.known.asleep.iter().enumerate().map(|(i, one)| {
                let project = one.project.clone();
                let name = crate::words::short(&project, &self.env.home);
                let waking = self.waking.as_ref().filter(|w| w.project == project);
                let since = if waking.is_some_and(|w| w.ask.is_none()) { "Waking".into() } else { ago(Some(one.since), now()) };
                div()
                    .child(
                        line(t)
                            .id(("sleeper", i))
                            .gap(px(14.))
                            .min_h(px(46.))
                            .child(path(name.clone()).flex_1())
                            .child(quiet(since, t).flex_none())
                            .child(div().flex_none().w(px(70.)).text_right().child(exact(one.freed)))
                            .child(
                                button(("wake", i), "Wake", Look::Small, !self.is_busy() && waking.is_none(), t, {
                                    on(cx, move |this, _, cx| this.wake(project.clone(), cx))
                                })
                                .aria_description(SharedString::from(name)),
                            ),
                    )
                    .children(waking.map(|w| self.wake_box(w, cx)))
            })))
            .into_any_element()
    }

    /// The commands someone has to allow, or what they say while they run.
    fn wake_box(&self, waking: &Waking, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let frame = div().mb(px(12.)).p(px(16.)).rounded(px(14.)).bg(t.raise).border_1().border_color(t.line).flex().flex_col().items_start().gap(px(12.));
        let Some(needs) = &waking.ask else {
            let says = if waking.says.is_empty() { "Starting".to_owned() } else { waking.says.clone() };
            return frame.child(say("wake-says", says.clone()).w_full().child(mono(says).truncate()));
        };
        let (project, commands) = (waking.project.clone(), needs.commands.clone());
        frame
            .child(small_heading("Run these to wake it?"))
            .children(needs.steps.iter().enumerate().map(|(i, (command, folder))| {
                let place = crate::words::short(folder, &self.env.home);
                div()
                    .id(("step", i))
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(format!("{command}, in {place}")))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(mono(command.clone()).px(px(10.)).py(px(4.)).rounded(px(7.)).bg(t.code).text_color(t.code_ink))
                    .child(quiet(format!("in {place}"), t))
            }))
            .child(
                say("wake-how", "They also run the project's own scripts, which can do anything you can. Byebytes asks once, and again if they change.")
                    .text_color(t.ink2),
            )
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(button("wake-yes", "Run and wake", Look::Solid, true, t, {
                        on(cx, move |this, _, cx| this.run_wake(project.clone(), commands.clone(), cx))
                    }))
                    .child(button("wake-no", "Not now", Look::Plain, true, t, {
                        on(cx, |this, _, cx| {
                            this.waking = None;
                            cx.notify();
                        })
                    })),
            )
    }

    /// Notes and evidence of a row, for the page with all the details.
    pub fn facts(&self, row: &Row) -> (Vec<String>, Vec<String>, String) {
        let report = &self.model.report;
        match row.from {
            From::Item(i) => report.items.get(i).map(|i| (i.evidence.clone(), i.notes.clone(), i.restore.clone())),
            From::Tree(i) => report.worktrees.get(i).map(|w| {
                let mut facts =
                    vec!["Nothing in it is uncommitted".into(), "Every commit is on a branch, a tag or a remote".into(), "Nobody has it open".into()];
                if let Some(branch) = &w.branch {
                    facts.push(format!("The branch {branch} stays in Git"));
                }
                let add = w.branch.as_ref().map_or("git worktree add".into(), |b| format!("git worktree add {} {b}", row.shown));
                (facts, vec![], add)
            }),
        }
        .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_that_comes_back_late_is_explained() {
        const GB: u64 = 1_000_000_000;
        let done = |removed: u64| Done { removed: removed * GB, free_before: 20 * GB, ..Done::default() };
        assert!(!is_late(&done(50), 69 * GB), "nearly all of it is back");
        assert!(!is_late(&done(1), 20 * GB), "too little to notice");
        assert_eq!(is_late(&done(50), 22 * GB), cfg!(target_os = "macos"));
    }
}
