//! What can go, as tiles: one for each folder, as large as the space it takes. A tile leaves at the
//! moment its folder is gone.

use crate::{
    fade::{Clock, toward},
    model::{Fate, From, Kind, Model, Row},
    theme::{HEADING, LEAD, SMALL, TILE, Theme, mix},
    words::{ago, count, exact, known_as, short, size as amount},
};
use bb_engine::bb_store::{Removal, now};
use bb_rules::Group;
use gpui::{
    App, Background, BorderStyle, Bounds, Corners, Font, FontWeight, Hsla, IntoElement, Pixels, Point, ShapedLine, SharedString, Styled, TextAlign, TextRun,
    Window, canvas, point, px, quad, size, transparent_black,
};
use std::{
    cell::{Cell as Slot, RefCell},
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

/// The size it is laid out for. It keeps this shape, whatever size it is drawn at.
const WIDE: f32 = 846.;
const HIGH: f32 = 400.;
pub const SHAPE: f32 = WIDE / HIGH;
/// Between two groups.
const APART: f32 = 12.;
/// Nobody can see or click a tile smaller than this many square points, so those become one.
const LEAST: f32 = 260.;
/// The most tiles for one group.
const MOST: usize = 36;
/// Even a tiny group is this wide, or it would look like a crack.
const NARROW: f32 = 64.;
/// How long a tile takes to leave, and how long the others take to move up.
const LEAVE: f32 = 0.5;
const MOVE: f32 = 0.45;
/// When many folders go at once, their tiles still leave one after the other.
const NEXT: Duration = Duration::from_millis(24);

/// How much is left of the other kinds while the pointer is on one.
const DIM: f32 = 0.4;

/// Where the map was drawn last, to tell which tile the pointer is on.
pub type Place = Rc<Slot<Bounds<Pixels>>>;

/// How bright each kind is, and which tiles have a ring. Both fade from one frame to the next.
#[derive(Default)]
pub struct Lights {
    kinds: HashMap<Option<usize>, f32>,
    rings: HashMap<SharedString, f32>,
    clock: Clock,
}

impl Lights {
    /// One frame further. It says whether there is more to come.
    fn step(&mut self, tiles: &[Tile], only: Option<usize>, over: Option<usize>, seconds: f32) -> bool {
        let mut is_fading = false;
        let mut fade = |now: &mut f32, to: f32| {
            *now = toward(*now, to, seconds);
            is_fading |= *now != to;
        };
        tiles.iter().for_each(|t| _ = self.kinds.entry(t.kind).or_insert(1.));
        for (kind, now) in &mut self.kinds {
            fade(now, if only.is_none() || only == *kind { 1. } else { DIM });
        }
        let over = over.and_then(|i| tiles.get(i)).map(|t| &t.says);
        over.iter().for_each(|says| _ = self.rings.entry((*says).clone()).or_insert(0.));
        for (says, now) in &mut self.rings {
            fade(now, if over == Some(says) { 1. } else { 0. });
        }
        self.rings.retain(|says, now| *now > 0. || over == Some(says));
        is_fading
    }
}

/// What to point out on the map.
#[derive(Clone, Copy, Default)]
pub struct Focus {
    /// Everything of another kind steps back.
    pub only: Option<usize>,
    /// This tile gets a ring.
    pub over: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Spot {
    fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    fn toward(&self, to: &Self, p: f32) -> Self {
        let f = |a: f32, b: f32| a + (b - a) * p;
        Self { x: f(self.x, to.x), y: f(self.y, to.y), w: f(self.w, to.w), h: f(self.h, to.h) }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Going,
    Staying,
    Kept,
    Held,
    /// Not a folder, but the space where some were.
    Free,
}

#[derive(Clone, Debug)]
pub struct Tile {
    pub at: Spot,
    pub state: State,
    /// Which rows of the model it stands for. Usually one.
    pub rows: Vec<usize>,
    /// Without one, it is the small ones of a whole group.
    pub kind: Option<usize>,
    pub name: SharedString,
    pub size: SharedString,
    /// The whole path, or else what it stands for.
    pub says: SharedString,
    pub note: SharedString,
    pub is_path: bool,
    group: usize,
    /// How far it is from one end of its group to the other, for its colour.
    along: f32,
    space: f32,
}

#[derive(Clone, Debug)]
pub struct Head {
    pub name: &'static str,
    pub size: SharedString,
    x: f32,
    w: f32,
}

#[derive(Clone, Default)]
pub struct Map {
    pub tiles: Rc<Vec<Tile>>,
    pub heads: Rc<Vec<Head>>,
    /// When each tile left during this cleanup, or will.
    left: Rc<HashMap<usize, Instant>>,
    last: Option<Instant>,
    /// Which tile each folder of this cleanup belongs to, and how many a tile still waits for.
    waits: Rc<HashMap<PathBuf, usize>>,
    open: HashMap<usize, usize>,
    /// Where tiles were before, and when they started to move.
    from: Rc<HashMap<usize, Spot>>,
    since: Option<Instant>,
}

pub fn group_number(group: Group) -> usize {
    match group {
        Group::Rebuild => 0,
        Group::Download => 1,
        Group::Look | Group::Report => 2,
    }
}

/// What the map shows besides the folders that a scan found.
#[derive(Clone, Copy, Debug)]
pub struct Rest<'a> {
    pub held: &'a [Removal],
    /// What the last cleanup removed.
    pub removed: u64,
    pub free: u64,
    pub home: &'a Path,
}

/// The groups, from left to right.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Bag {
    Free,
    Group(usize),
    Held,
    Kept,
}

impl Bag {
    fn name(self) -> &'static str {
        match self {
            Self::Free => "",
            Self::Group(0) => "Rebuilds itself",
            Self::Group(1) => "Downloads again",
            Self::Group(_) => "Look first",
            Self::Held => "On hold",
            Self::Kept => "Kept",
        }
    }
}

/// Fill an area with pieces that are as square as they can be, in the order they come.
fn squares(values: &[f32], mut area: Spot) -> Vec<Spot> {
    let scale = area.w * area.h / values.iter().sum::<f32>().max(f32::MIN_POSITIVE);
    let mut spots = Vec::with_capacity(values.len());
    let mut rest = values;
    while !rest.is_empty() {
        let side = area.w.min(area.h).max(f32::MIN_POSITIVE);
        // How far the worst piece of a row is from a square.
        let worst = |n: usize| {
            let row = rest.iter().take(n).map(|v| v * scale);
            let (all, big, small) = row.fold((0f32, 0f32, f32::MAX), |(all, big, small), v| (all + v, big.max(v), small.min(v)));
            (side * side * big / (all * all)).max(all * all / (side * side * small))
        };
        let mut n = 1;
        while n < rest.len() && worst(n + 1) <= worst(n) {
            n += 1;
        }
        let (row, after) = rest.split_at(n);
        let deep = row.iter().sum::<f32>() * scale / side;
        let mut along = 0.;
        for value in row {
            let long = value * scale / deep.max(f32::MIN_POSITIVE);
            spots.push(match area.w >= area.h {
                true => Spot { x: area.x, y: area.y + along, w: deep, h: long },
                false => Spot { x: area.x + along, y: area.y, w: long, h: deep },
            });
            along += long;
        }
        if area.w >= area.h {
            (area.x, area.w) = (area.x + deep, (area.w - deep).max(0.));
        } else {
            (area.y, area.h) = (area.y + deep, (area.h - deep).max(0.));
        }
        rest = after;
    }
    spots
}

/// How wide each group is: as much as it holds, but never too narrow to see.
fn widths(totals: &[f32]) -> Vec<f32> {
    let room = WIDE - APART * totals.len().saturating_sub(1) as f32;
    let mut narrow = vec![false; totals.len()];
    loop {
        let fixed = narrow.iter().filter(|n| **n).count() as f32 * NARROW;
        let rest: f32 = totals.iter().zip(&narrow).filter(|(_, n)| !**n).map(|(t, _)| t).sum();
        let wide = |total: f32| total / rest.max(f32::MIN_POSITIVE) * (room - fixed);
        let more: Vec<bool> = totals.iter().zip(&narrow).map(|(t, n)| *n || wide(*t) < NARROW).collect();
        if more == narrow || more.iter().all(|n| *n) {
            return totals.iter().zip(&narrow).map(|(t, n)| if *n { NARROW } else { wide(*t) }).collect();
        }
        narrow = more;
    }
}

fn blank(state: State, group: usize, space: u64) -> Tile {
    Tile {
        at: Spot::default(),
        state,
        rows: vec![],
        kind: None,
        name: SharedString::default(),
        size: SharedString::default(),
        says: SharedString::default(),
        note: SharedString::default(),
        is_path: false,
        group,
        along: 0.,
        space: space as f32,
    }
}

/// A folder without its words yet, because most of a long list is too small for a tile of its own.
fn folder(at: usize, row: &Row, kind: &Kind) -> Tile {
    let state = match row.fate {
        Fate::Kept => State::Kept,
        _ if row.ticked => State::Going,
        _ => State::Staying,
    };
    Tile { rows: vec![at], kind: Some(row.kind), is_path: true, ..blank(state, group_number(kind.group), row.frees) }
}

fn with_words(tile: Tile, model: &Model, home: &Path) -> Tile {
    let row = tile.rows.first().and_then(|r| model.rows.get(*r));
    let (Some(row), Some(kind)) = (row, tile.kind.and_then(|k| model.kinds.get(k))) else { return tile };
    let more = match () {
        () if tile.state == State::Kept => "kept".into(),
        () if kind.tool_only => "use its own tool".into(),
        () if row.is_shared => "shared by your projects".into(),
        () => ago(row.changed, now()).to_lowercase(),
    };
    // A worktree has a name of its own.
    let project = row.project.as_deref().filter(|_| matches!(row.from, From::Item(_)));
    Tile {
        name: known_as(&row.path, project, home).into(),
        size: exact(row.frees).into(),
        says: row.shown.clone().into(),
        note: format!("{}, {more}", exact(row.frees)).into(),
        ..tile
    }
}

/// All the small ones of a group.
fn small(tiles: &[Tile], state: State, group: usize) -> Tile {
    let space: f32 = tiles.iter().map(|t| t.space).sum();
    let going: f32 = tiles.iter().filter(|t| t.state == State::Going).map(|t| t.space).sum();
    let (all, ticked) = (tiles.len() as u64, tiles.iter().filter(|t| t.state == State::Going).count() as u64);
    let state = if ticked > 0 { State::Going } else { state };
    let note = if ticked > 0 && ticked < all { format!("{}, {} of {} go", exact(going as u64), count(ticked), count(all)) } else { exact(space as u64) };
    Tile {
        rows: tiles.iter().flat_map(|t| t.rows.clone()).collect(),
        name: format!("{} small", count(all)).into(),
        size: exact(space as u64).into(),
        says: format!("{} small folders", count(all)).into(),
        note: note.into(),
        ..blank(state, group, space as u64)
    }
}

impl Map {
    pub fn new(model: &Model, rest: &Rest) -> Self {
        let mut bags: BTreeMap<Bag, Vec<Tile>> = BTreeMap::new();
        for (i, row) in model.rows.iter().enumerate().filter(|(_, r)| !matches!(r.fate, Fate::Gone | Fate::Held)) {
            let Some(kind) = model.kinds.get(row.kind).filter(|k| k.group != Group::Report) else { continue };
            let bag = if row.fate == Fate::Kept { Bag::Kept } else { Bag::Group(group_number(kind.group)) };
            bags.entry(bag).or_default().push(folder(i, row, kind));
        }
        for held in rest.held {
            let what = &held.what;
            let tile = Tile {
                name: known_as(&what.path, None, rest.home).into(),
                size: exact(what.frees).into(),
                says: short(&what.path, rest.home).into(),
                note: format!("{}, on hold", exact(what.frees)).into(),
                is_path: true,
                ..blank(State::Held, 2, what.frees)
            };
            bags.entry(Bag::Held).or_default().push(tile);
        }
        if rest.removed > 0 {
            let tile = Tile { name: amount(rest.removed).into(), note: "free again".into(), ..blank(State::Free, 0, rest.removed) };
            bags.insert(Bag::Free, vec![tile]);
        } else if bags.is_empty() {
            bags.insert(Bag::Free, vec![Tile { name: amount(rest.free).into(), note: "free".into(), ..blank(State::Free, 0, 1) }]);
        }
        let totals: Vec<f32> = bags.values().map(|tiles| tiles.iter().map(|t| t.space).sum::<f32>().max(1.)).collect();
        let (mut tiles, mut heads, mut x) = (vec![], vec![], 0.);
        for (((bag, mut all), total), w) in bags.into_iter().zip(&totals).zip(widths(&totals)) {
            let area = Spot { x, y: 0., w, h: HIGH };
            heads.push(Head { name: bag.name(), size: amount(*total as u64).into(), x: x / WIDE, w: w / WIDE });
            all.sort_by(|a, b| b.space.total_cmp(&a.space));
            let least = total * LEAST / (w * HIGH);
            let mut large = all.iter().take(MOST).take_while(|t| t.space >= least).count();
            // One small one alone may as well be itself.
            if all.len() == large + 1 {
                large += 1;
            }
            let others = all.split_off(large);
            // Folders of one kind stay together, the largest kind first.
            let mut kinds: Vec<(Option<usize>, Vec<Tile>)> = vec![];
            for tile in all {
                match kinds.iter_mut().find(|(kind, _)| *kind == tile.kind) {
                    Some((_, tiles)) => tiles.push(tile),
                    None => kinds.push((tile.kind, vec![tile])),
                }
            }
            let space = |tiles: &[Tile]| tiles.iter().map(|t| t.space.max(least)).sum::<f32>();
            kinds.sort_by(|a, b| space(&b.1).total_cmp(&space(&a.1)));
            if let Some(first) = others.first() {
                kinds.push((None, vec![small(&others, first.state, first.group)]));
            }
            let sizes: Vec<f32> = kinds.iter().map(|(_, tiles)| space(tiles)).collect();
            for ((_, kind), inside) in kinds.into_iter().zip(squares(&sizes, area)) {
                let sizes: Vec<f32> = kind.iter().map(|t| t.space.max(least)).collect();
                for (tile, at) in kind.into_iter().zip(squares(&sizes, inside)) {
                    let along = (at.x - x + at.y * 0.3) / (w + HIGH * 0.3);
                    tiles.push(Tile {
                        at: Spot { x: at.x / WIDE, y: at.y / HIGH, w: at.w / WIDE, h: at.h / HIGH },
                        along,
                        ..with_words(tile, model, rest.home)
                    });
                }
            }
            x += w + APART;
        }
        Self { tiles: Rc::new(tiles), heads: Rc::new(heads), ..Self::default() }
    }

    /// The same, but every tile moves there from where it was in the old one.
    pub fn after(mut self, old: &Self) -> Self {
        let before: HashMap<&str, Spot> = old.tiles.iter().filter(|t| t.state != State::Free).map(|t| (t.says.as_ref(), t.at)).collect();
        let from: HashMap<usize, Spot> = self.tiles.iter().enumerate().filter_map(|(i, t)| before.get(t.says.as_ref()).map(|spot| (i, *spot))).collect();
        let is_same = from.len() == self.tiles.len() && self.tiles.iter().enumerate().all(|(i, t)| from.get(&i) == Some(&t.at));
        // When nothing is there from before, there is nothing to follow with the eyes.
        if !is_same && !from.is_empty() {
            self.since = Some(Instant::now());
            self.from = Rc::new(from);
        }
        self
    }

    /// Remember which tile each ticked folder has, before they go.
    pub fn expect(&mut self, model: &Model) {
        let going = |r: &usize| model.rows.get(*r).filter(|r| r.ticked && r.fate == Fate::Free);
        let mut waits = HashMap::new();
        self.open.clear();
        for (i, tile) in self.tiles.iter().enumerate().filter(|(_, t)| !t.rows.is_empty()) {
            waits.extend(tile.rows.iter().filter_map(going).map(|row| (row.path.clone(), i)));
            // Everything in it, so a tile stays as long as anything in it does.
            self.open.insert(i, tile.rows.len());
        }
        self.waits = Rc::new(waits);
    }

    /// A folder is gone. Its tile leaves once nothing of it is left, `at_once` for people who want less motion.
    pub fn went(&mut self, path: &Path, at_once: bool) {
        let Some(tile) = self.waits.get(path).copied() else { return };
        let Some(open) = self.open.get_mut(&tile) else { return };
        *open = open.saturating_sub(1);
        if *open > 0 || self.left.contains_key(&tile) {
            return;
        }
        let now = Instant::now();
        let start = match self.last {
            _ if at_once => now.checked_sub(Duration::from_secs_f32(LEAVE)).unwrap_or(now),
            Some(last) => now.max(last + NEXT),
            None => now,
        };
        self.last = Some(start);
        let mut left = (*self.left).clone();
        left.insert(tile, start);
        self.left = Rc::new(left);
    }

    /// Tiles are still on their way out.
    pub fn is_leaving(&self) -> bool {
        self.last.is_some_and(|start| start.elapsed().as_secs_f32() < LEAVE || start > Instant::now())
    }

    pub fn is_moving(&self) -> bool {
        self.is_leaving() || self.since.is_some_and(|t| t.elapsed().as_secs_f32() < MOVE)
    }

    /// How far a tile is on its way out: not at all, or from 0 to 1.
    fn leaving(&self, tile: usize) -> Option<f32> {
        let start = self.left.get(&tile)?;
        Instant::now().checked_duration_since(*start).map(|t| (t.as_secs_f32() / LEAVE).min(1.))
    }

    /// The tile under the pointer.
    pub fn tile_at(&self, at: Point<Pixels>, place: Bounds<Pixels>) -> Option<usize> {
        if !place.contains(&at) {
            return None;
        }
        let (x, y) = ((at.x - place.left()) / place.size.width, (at.y - place.top()) / place.size.height);
        self.tiles.iter().position(|t| t.state != State::Free && t.at.has(x, y)).filter(|i| !self.left.contains_key(i))
    }

    /// The next tile in the direction of an arrow key.
    pub fn next(&self, tile: Option<usize>, key: &str) -> Option<usize> {
        let first = self.tiles.iter().position(|t| t.state != State::Free);
        let last = self.tiles.iter().rposition(|t| t.state != State::Free);
        let Some((i, now)) = tile.and_then(|i| self.tiles.get(i).map(|t| (i, t.at))) else {
            return matches!(key, "left" | "right" | "up" | "down" | "home" | "end").then_some(first).flatten();
        };
        let (dx, dy) = match key {
            "left" => (-1., 0.),
            "right" => (1., 0.),
            "up" => (0., -1.),
            "down" => (0., 1.),
            "home" => return first,
            "end" => return last,
            _ => return None,
        };
        // From the middle of this one outward, until it meets another.
        let (x, y) = (now.x + now.w / 2., now.y + now.h / 2.);
        let steps = (1..=400).map(|s| s as f32 / 400.);
        let meets = |s: f32| self.tiles.iter().position(|t| t.state != State::Free && t.at.has(x + dx * s, y + dy * s)).filter(|t| *t != i);
        steps.map(meets).find_map(|t| t).or(Some(i))
    }

    /// Draw it. The small one in the panel has no words.
    pub fn draw(&self, t: Theme, focus: Focus, words: bool, place: Place, lights: Rc<RefCell<Lights>>) -> impl IntoElement {
        let map = self.clone();
        canvas(
            |_, _, _| {},
            move |area, (), window, cx| {
                place.set(area);
                let mut lights = lights.borrow_mut();
                let passed = if cx.reduce_motion() { f32::INFINITY } else { lights.clock.passed() };
                let is_fading = lights.step(&map.tiles, focus.only, focus.over, passed);
                lights.clock.go_on(is_fading);
                map.paint(area, &t, &lights, words, window, cx);
                if is_fading || map.is_moving() {
                    window.request_animation_frame();
                }
            },
        )
        .w_full()
        .aspect_ratio(SHAPE)
    }

    /// The names of the groups, above their tiles.
    pub fn draw_heads(&self, t: Theme) -> impl IntoElement {
        let heads = self.heads.clone();
        canvas(
            |_, _, _| {},
            move |area, (), window, cx| {
                for head in heads.iter().filter(|h| !h.name.is_empty()) {
                    let (x, w) = (area.left() + area.size.width * head.x, area.size.width * head.w);
                    let high = area.size.height;
                    let name = head.name.into();
                    let Some(name) = shaped(&name, px(SMALL), FontWeight::BOLD, t.ink, w, window) else { continue };
                    let _ = name.paint(point(x, area.top()), high, TextAlign::Left, None, window, cx);
                    let room = w - name.width - px(10.);
                    if let Some(size) = shaped(&head.size, px(SMALL), FontWeight::NORMAL, t.ink2, room, window).filter(|s| s.text == head.size) {
                        let _ = size.paint(point(x + w - size.width, area.top()), high, TextAlign::Left, None, window, cx);
                    }
                }
            },
        )
        .w_full()
        .h(px(20.))
    }

    fn paint(&self, area: Bounds<Pixels>, t: &Theme, lights: &Lights, words: bool, window: &mut Window, cx: &mut App) {
        let mut rings = vec![];
        let gap = px(if area.size.width > px(500.) { 3. } else { 2. });
        // The last tile ends at the edge.
        let whole = size(area.size.width + gap, area.size.height + gap);
        let moved = self.since.map_or(1., |t| (t.elapsed().as_secs_f32() / MOVE).min(1.));
        let moved = 1. - (1. - moved).powi(3);
        // Whatever leaves is on top.
        let (going, still): (Vec<_>, Vec<_>) = self.tiles.iter().enumerate().partition(|(i, _)| self.leaving(*i).is_some());
        for (i, tile) in still.into_iter().chain(going) {
            let before = self.from.get(&i);
            let at = before.map_or(tile.at, |b| b.toward(&tile.at, moved));
            let mut alpha = if self.since.is_some() && before.is_none() { moved } else { 1. };
            alpha *= lights.kinds.get(&tile.kind).copied().unwrap_or(1.);
            let mut block = Bounds::new(
                area.origin + point(whole.width * at.x, whole.height * at.y),
                size((whole.width * at.w - gap).max(px(1.)), (whole.height * at.h - gap).max(px(1.))),
            );
            if let Some(p) = self.leaving(i) {
                if p >= 1. {
                    continue;
                }
                let grow = size(block.size.width * 0.1 * p, block.size.height * 0.1 * p);
                block.origin -= point(grow.width / 2., grow.height / 2. + px(26.) * p);
                block.size = block.size + grow;
                alpha *= 1. - p * p;
            }
            tile.paint(block, t, alpha, words, window, cx);
            rings.extend(lights.rings.get(&tile.says).map(|ring| (block.dilate(px(1.)), *ring)));
        }
        for (block, ring) in rings {
            window.paint_quad(quad(block, px(7.), transparent_black(), px(2.), t.ink.opacity(ring), BorderStyle::default()));
        }
    }
}

impl Tile {
    /// How many bytes it stands for.
    pub fn space(&self) -> f32 {
        self.space
    }

    /// It is about AI models, worktrees and the like.
    pub fn needs_a_look(&self) -> bool {
        self.group == 2
    }

    fn paint(&self, block: Bounds<Pixels>, t: &Theme, alpha: f32, words: bool, window: &mut Window, cx: &mut App) {
        let (from, to) = t.group(self.group);
        let color = mix(from, to, self.along);
        let (inside, edge, ink) = match self.state {
            State::Going => (color, transparent_black(), t.on_tile),
            State::Staying => (color.opacity(0.13), color, t.ink),
            State::Kept | State::Held => (t.stay, t.kept, t.ink),
            State::Free => (transparent_black(), t.free, t.ink),
        };
        let (w, h) = (block.size.width, block.size.height);
        let radii = Corners::all((w.min(h) * 0.2).min(px(if self.state == State::Free { 12. } else { 6. })));
        let border = px(if self.state == State::Going { 0. } else { 1.5 });
        window.paint_quad(quad(block, radii, inside.opacity(alpha), border, edge.opacity(alpha), BorderStyle::default()));
        if !words {
            return;
        }
        let ink = ink.opacity(alpha);
        if self.state == State::Free {
            let (name, note) = if w > px(130.) { (HEADING, LEAD) } else { (LEAD, TILE) };
            let middle = block.top() + h / 2.;
            for (text, size, weight, color, top) in
                [(&self.name, name, FontWeight::SEMIBOLD, ink, middle - px(name * 1.3)), (&self.note, note, FontWeight::NORMAL, t.ink2.opacity(alpha), middle)]
            {
                if let Some(line) = shaped(text, px(size), weight, color, w - px(12.), window) {
                    let left = block.left() + (w - line.width) / 2.;
                    let _ = line.paint(point(left, top), px(size * 1.3), TextAlign::Left, None, window, cx);
                }
            }
            return;
        }
        let two = h >= px(44.);
        let name = if w > px(120.) && h > px(80.) { LEAD } else { TILE };
        let side = px(if w < px(72.) { 6. } else { 9. });
        let (left, room) = (block.left() + side, w - side * 2.);
        if h < px(22.) {
            return;
        }
        let line = shaped(&self.name, px(name), FontWeight::SEMIBOLD, ink, room, window);
        let size = shaped(&self.size, px(TILE), FontWeight::NORMAL, ink, room, window).filter(|s| s.text == self.size);
        // A name that does not fit is below the map as soon as someone points at it.
        let both = two && line.is_some();
        let (first, second) = if line.is_some() { (line, size.filter(|_| both)) } else { (size, None) };
        let high = px(name * 1.25);
        let top = if two { block.top() + side.min(px(7.)) } else { block.top() + (h - high) / 2. };
        for (line, top) in [(first, top), (second, top + high)] {
            if let Some(line) = line {
                let _ = line.paint(point(left, top), high, TextAlign::Left, None, window, cx);
            }
        }
    }
}

/// One line that fits, with three dots when it had to be cut, or nothing when too little of it would be left.
fn shaped(text: &SharedString, size: Pixels, weight: FontWeight, color: Hsla, room: Pixels, window: &Window) -> Option<ShapedLine> {
    let font = Font { weight, ..window.text_style().font() };
    let run = TextRun { len: text.len(), font: font.clone(), color, background_color: None, underline: None, strikethrough: None };
    let system = window.text_system();
    let whole = system.shape_line(text.clone(), size, std::slice::from_ref(&run), None);
    if whole.width <= room {
        return Some(whole);
    }
    if room < size * 3.2 {
        return None;
    }
    let runs = [run];
    let (cut, runs) = system.line_wrapper(font, size).truncate_line(text.clone(), room, "…", &runs, gpui::TruncateFrom::End);
    Some(system.shape_line(cut, size, &runs, None))
}

/// The whole disk in one thin line: how much each part has, and what it looks like.
pub fn strip(parts: Vec<(u64, Background)>, free: u64, t: Theme) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |area, (), window, _| {
            let total = (parts.iter().map(|p| p.0).sum::<u64>() + free).max(1) as f32;
            let round = area.size.height / 2.;
            let mut x = area.left();
            for (i, (bytes, look)) in parts.iter().enumerate() {
                let w = area.size.width * (*bytes as f32 / total);
                let left = if i == 0 || x == area.left() { round.min(w) } else { px(0.) };
                let radii = Corners { top_left: left, bottom_left: left, ..Corners::default() };
                window.paint_quad(quad(
                    Bounds::new(point(x, area.top()), size(w, area.size.height)),
                    radii,
                    *look,
                    px(0.),
                    transparent_black(),
                    BorderStyle::default(),
                ));
                x += w;
            }
            let rest = area.right() - x;
            let radii = Corners { top_right: round.min(rest), bottom_right: round.min(rest), ..Corners::default() };
            window.paint_quad(quad(
                Bounds::new(point(x, area.top()), size(rest, area.size.height)),
                radii,
                transparent_black(),
                px(1.5),
                t.free,
                BorderStyle::default(),
            ));
        },
    )
    .w_full()
    .h(px(14.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Sum;

    const HOME: &str = "/home/me";

    /// Rows as `(kind, bytes, fate, ticked)`. Kinds come in the order of their groups.
    fn model(kinds: &[Group], rows: &[(usize, u64, Fate, bool)]) -> Model {
        let kind =
            |group: &Group| Kind { rules: vec![], name: "kind".into(), group: *group, tool_only: false, back: String::new(), rows: 0..0, sum: Sum::default() };
        let row = |(i, (kind, frees, fate, ticked)): (usize, &(usize, u64, Fate, bool))| Row {
            from: From::Item(i),
            kind: *kind,
            path: format!("{HOME}/{i}/target").into(),
            project: None,
            shown: format!("~/{i}/target"),
            frees: *frees,
            files: 1,
            changed: None,
            recent: false,
            is_shared: false,
            fate: *fate,
            ticked: *ticked,
        };
        Model { kinds: kinds.iter().map(kind).collect(), rows: rows.iter().enumerate().map(row).collect(), ..Model::default() }
    }

    fn map(model: &Model, removed: u64) -> Map {
        Map::new(model, &Rest { held: &[], removed, free: 5, home: Path::new(HOME) })
    }

    /// Numbers that look random, and are the same every time.
    fn numbers(mut seed: u64) -> impl FnMut(u64) -> u64 {
        move |below| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % below.max(1)
        }
    }

    #[test]
    fn other_kinds_fade_and_can_turn_around() {
        let tiles = map(&model(&[Group::Rebuild, Group::Download], &[(0, 50, Fate::Free, true), (1, 50, Fate::Free, true)]), 0).tiles;
        let mut lights = Lights::default();
        let frame = 1. / 60.;
        // Nothing to do, so no more frames are asked for.
        assert!(!lights.step(&tiles, None, None, 0.));
        // The first frame of a change changes nothing yet, and the next ones only a little.
        assert!(lights.step(&tiles, Some(0), Some(0), 0.));
        assert_eq!((lights.kinds[&Some(0)], lights.kinds[&Some(1)], lights.rings[&tiles[0].says]), (1., 1., 0.));
        assert!(lights.step(&tiles, Some(0), Some(0), frame));
        let dim = lights.kinds[&Some(1)];
        assert!(dim < 1. && dim > 0.8, "{dim}");
        // Halfway it turns around from where it is.
        assert!(lights.step(&tiles, Some(1), Some(1), frame));
        assert!(lights.kinds[&Some(1)] > dim && lights.kinds[&Some(0)] < 1.);
        while lights.step(&tiles, Some(1), Some(1), frame) {}
        assert_eq!((lights.kinds[&Some(0)], lights.kinds[&Some(1)]), (DIM, 1.));
        assert_eq!((lights.rings.len(), lights.rings[&tiles[1].says]), (1, 1.));
        while lights.step(&tiles, None, None, frame) {}
        assert!(lights.rings.is_empty() && lights.kinds.values().all(|l| *l == 1.));
    }

    #[test]
    fn any_folders_fill_the_map() {
        const GROUPS: [Group; 5] = [Group::Rebuild, Group::Rebuild, Group::Download, Group::Look, Group::Report];
        for seed in 0..300 {
            let mut n = numbers(seed);
            let rows: Vec<_> = (0..n([3, 60, 3000][seed as usize % 3]))
                .map(|_| {
                    let bytes = [0, n(5_000), n(900_000_000), n(40_000_000_000), n(3_000_000_000_000)][n(5) as usize];
                    (n(5) as usize, bytes, if n(8) == 0 { Fate::Kept } else { Fate::Free }, n(2) == 0)
                })
                .collect();
            let m = model(&GROUPS, &rows);
            let map = map(&m, if seed % 4 == 0 { n(90_000_000_000) } else { 0 });
            assert!(!map.tiles.is_empty() && map.tiles.len() <= 5 * (MOST + 2), "{seed}: {}", map.tiles.len());
            // Every folder that can go is on exactly one tile, and nothing else is.
            let mut on: Vec<usize> = map.tiles.iter().flat_map(|t| t.rows.clone()).collect();
            on.sort_unstable();
            assert_eq!(on, rows.iter().enumerate().filter(|(_, r)| r.0 < 4).map(|(i, _)| i).collect::<Vec<_>>(), "{seed}");
            let apart = map.heads.len().saturating_sub(1) as f32 * APART / WIDE;
            let filled: f32 = map.tiles.iter().map(|t| t.at.w * t.at.h).sum();
            assert!((filled + apart - 1.).abs() < 0.01, "{seed}: {filled} and {apart}");
            for (i, a) in map.tiles.iter().enumerate() {
                let a = a.at;
                assert!(a.x >= -0.001 && a.y >= -0.001 && a.x + a.w <= 1.001 && a.y + a.h <= 1.001, "{seed}: {a:?}");
                assert!(a.w * WIDE * a.h * HIGH > LEAST * 0.5, "{seed}: {a:?} is too small to click");
                for b in map.tiles.iter().skip(i + 1).map(|t| t.at) {
                    let over = |a: f32, aw: f32, b: f32, bw: f32| (a + aw).min(b + bw) - a.max(b);
                    assert!(over(a.x, a.w, b.x, b.w) < 0.001 || over(a.y, a.h, b.y, b.h) < 0.001, "{seed}: {a:?} and {b:?}");
                }
            }
        }
    }

    #[test]
    fn a_tile_is_as_large_as_its_folder() {
        let m = model(&[Group::Rebuild], &[(0, 60, Fate::Free, true), (0, 30, Fate::Free, true), (0, 10, Fate::Free, false)]);
        let areas: Vec<f32> = map(&m, 0).tiles.iter().map(|t| t.at.w * t.at.h).collect();
        for (area, share) in areas.iter().zip([0.6, 0.3, 0.1]) {
            assert!((area - share).abs() < 0.001, "{areas:?}");
        }
    }

    #[test]
    fn the_pointer_and_the_arrows_find_every_tile() {
        let mut n = numbers(3);
        let rows: Vec<_> = (0..40).map(|_| (n(3) as usize, 1 + n(9_000_000_000), Fate::Free, true)).collect();
        let map = map(&model(&[Group::Rebuild, Group::Download, Group::Look], &rows), 0);
        let place = Bounds::new(point(px(100.), px(50.)), size(px(WIDE), px(HIGH)));
        for (i, tile) in map.tiles.iter().enumerate() {
            let middle = point(px(100. + (tile.at.x + tile.at.w / 2.) * WIDE), px(50. + (tile.at.y + tile.at.h / 2.) * HIGH));
            assert_eq!(map.tile_at(middle, place), Some(i));
        }
        assert_eq!(map.tile_at(point(px(5.), px(5.)), place), None);
        assert_eq!(map.tile_at(point(px(0.), px(0.)), Bounds::default()), None);
        assert_eq!((map.next(None, "right"), map.next(None, "a"), map.next(Some(0), "end")), (Some(0), None, Some(map.tiles.len() - 1)));
        let mut seen = vec![0];
        let mut at = 0;
        while let Some(from) = seen.get(at).copied() {
            for key in ["left", "right", "up", "down"] {
                let next = map.next(Some(from), key).unwrap();
                if !seen.contains(&next) {
                    seen.push(next);
                }
            }
            at += 1;
        }
        assert_eq!(seen.len(), map.tiles.len(), "the arrow keys never get to some tiles");
    }

    #[test]
    fn a_tile_leaves_when_nothing_of_it_is_left() {
        let mut rows = vec![(0, 9_000_000_000, Fate::Free, true), (0, 4_000_000_000, Fate::Free, false)];
        rows.extend((0..3).map(|_| (0, 1_000, Fate::Free, true)));
        let m = model(&[Group::Rebuild], &rows);
        let mut map = map(&m, 0);
        assert_eq!(map.tiles.iter().map(|t| t.name.as_ref()).collect::<Vec<_>>(), ["0", "1", "3 small"]);
        map.expect(&m);
        let path = |i: usize| m.rows[i].path.clone();
        map.went(&path(0), true);
        map.went(Path::new("/somewhere/else"), true);
        assert_eq!(map.left.keys().copied().collect::<Vec<_>>(), [0]);
        for i in [2, 3] {
            map.went(&path(i), true);
        }
        assert_eq!(map.left.len(), 1, "one of the small ones is still there");
        map.went(&path(4), true);
        assert_eq!(map.left.len(), 2);
        assert!(!map.is_leaving(), "nothing moves for people who want less motion");
        let place = Bounds::new(point(px(0.), px(0.)), size(px(WIDE), px(HIGH)));
        assert_eq!(map.tile_at(point(px(5.), px(5.)), place), None, "it is gone");
    }

    #[test]
    fn many_tiles_leave_one_after_the_other() {
        let rows: Vec<_> = (0..20).map(|_| (0, 1_000_000_000, Fate::Free, true)).collect();
        let m = model(&[Group::Rebuild], &rows);
        let mut map = map(&m, 0);
        map.expect(&m);
        for row in &m.rows {
            map.went(&row.path, false);
        }
        let mut starts: Vec<Instant> = map.left.values().copied().collect();
        starts.sort_unstable();
        assert!(starts.windows(2).all(|w| w[1] - w[0] >= NEXT));
        assert!(map.is_leaving() && map.is_moving());
    }

    #[test]
    fn what_was_removed_is_free_again() {
        let m = model(&[Group::Rebuild, Group::Look], &[(0, 90, Fate::Gone, true), (1, 10, Fate::Free, false)]);
        let map = map(&m, 90);
        assert_eq!(map.tiles.iter().map(|t| t.state).collect::<Vec<_>>(), [State::Free, State::Staying]);
        assert!(map.tiles[0].at.w > 0.85);
        // And without anything at all, there is still something to see.
        let empty = super::Map::new(&Model::default(), &Rest { held: &[], removed: 0, free: 31_000_000_000, home: Path::new(HOME) });
        assert_eq!((empty.tiles.len(), empty.tiles[0].name.as_ref(), empty.tiles[0].at.w), (1, "31 GB", 1.));
    }

    #[test]
    fn tiles_move_from_where_they_were() {
        let before = map(&model(&[Group::Rebuild], &[(0, 60, Fate::Free, true), (0, 40, Fate::Free, true)]), 0);
        let same = map(&model(&[Group::Rebuild], &[(0, 60, Fate::Free, false), (0, 40, Fate::Free, true)]), 0).after(&before);
        assert!(!same.is_moving(), "a tick changes no size");
        let kept = map(&model(&[Group::Rebuild], &[(0, 60, Fate::Kept, false), (0, 40, Fate::Free, true)]), 0).after(&before);
        assert!(kept.is_moving());
        assert!(!before.after(&Map::default()).is_moving(), "the first one is just there");
    }
}
