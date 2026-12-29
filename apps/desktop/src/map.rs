//! The disk as blocks. Whatever leaves goes with a flash and a small jump.

use crate::{
    model::{Cell, Model},
    theme::{Theme, gradient, lighter, mix},
};
use bb_rules::Group;
use gpui::{
    App, AvailableSpace, BorderStyle, Bounds, BoxShadow, Corners, Element, ElementId, GlobalElementId, Hsla, InspectorElementId, IntoElement, LayoutId, Pixels,
    Point, Style, Styled, Window, canvas, point, px, quad, size, transparent_black,
};
use std::{cell::Cell as Slot, collections::HashMap, rc::Rc, time::Instant};

/// The most blocks a map has.
pub const BLOCKS: usize = 512;
/// How long one block takes to leave.
pub const LEAVE: f32 = 0.55;
/// The part of each step that stays empty, up to a few pixels.
const GAP: f32 = 0.15;
const MOST: Pixels = px(4.);

/// Where the map was drawn last, to tell which block the pointer is on.
pub type Place = Rc<Slot<Bounds<Pixels>>>;

/// Small blocks in rows, each as wide as what is around them, whatever that is.
pub struct Tiles(pub Vec<Hsla>);

impl Tiles {
    const STEP: f32 = 21.;
    const GAP: Pixels = px(3.);

    /// How many fit side by side, and from one to the next.
    fn fit(width: Pixels) -> (usize, Pixels) {
        let columns = (((width + Self::GAP) / px(Self::STEP)) as usize).max(1);
        (columns, (width + Self::GAP) / columns as f32)
    }
}

impl Element for Tiles {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, _: &mut App) -> (LayoutId, ()) {
        let all = self.0.len();
        let style = Style { size: size(gpui::relative(1.).into(), gpui::Length::Auto), ..Style::default() };
        let layout = window.request_measured_layout(style, move |known, space, _, _| {
            let width = known.width.unwrap_or(match space.width {
                AvailableSpace::Definite(w) => w,
                _ => px(Self::STEP * 10.),
            });
            let (columns, step) = Self::fit(width);
            size(width, (step * all.div_ceil(columns) as f32 - Self::GAP).max(px(0.)))
        });
        (layout, ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, (): &mut (), _: &mut Window, _: &mut App) {}

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        area: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        let (columns, step) = Self::fit(area.size.width);
        let side = step - Self::GAP;
        for (i, color) in self.0.iter().enumerate() {
            let at = area.origin + point(step * (i % columns) as f32, step * (i / columns) as f32);
            window.paint_quad(quad(Bounds::new(at, size(side, side)), Corners::all(px(4.)), *color, px(0.), transparent_black(), BorderStyle::default()));
        }
    }
}

#[derive(Clone, Default)]
pub struct Map {
    pub cells: Rc<Vec<Cell>>,
    /// Blocks that left during this cleanup, and when.
    pub left: Rc<HashMap<usize, Instant>>,
    /// The group of each kind.
    pub groups: Rc<Vec<usize>>,
}

pub fn group_number(group: Group) -> usize {
    match group {
        Group::Rebuild => 0,
        Group::Download => 1,
        Group::Look | Group::Report => 2,
    }
}

impl Map {
    pub fn new(cells: Vec<Cell>, model: &Model) -> Self {
        let groups = model.kinds.iter().map(|k| group_number(k.group)).collect();
        Self { cells: Rc::new(cells), left: Rc::default(), groups: Rc::new(groups) }
    }

    /// Columns and rows, about twice as wide as high, with as few places left over as possible.
    fn shape(&self) -> (usize, usize) {
        let blocks = self.cells.len().max(1);
        let rows = ((blocks as f32 / 2.0).sqrt().ceil() as usize).max(1);
        (blocks.div_ceil(rows), rows)
    }

    /// From one block to the next, and how much of that is empty. The last column ends at the edge, so
    /// there is one gap less than there are columns.
    fn step(width: Pixels, columns: usize) -> (Pixels, Pixels) {
        let step = width / (columns as f32 - GAP).max(1.);
        if step * GAP <= MOST { (step, step * GAP) } else { ((width + MOST) / columns as f32, MOST) }
    }

    fn kind(cell: Cell) -> Option<usize> {
        match cell {
            Cell::Kind(kind, _) | Cell::Gone(kind) => Some(kind),
            _ => None,
        }
    }

    pub fn is_moving(&self) -> bool {
        self.left.values().any(|t| t.elapsed().as_secs_f32() < LEAVE)
    }

    /// The kind under the pointer.
    pub fn kind_at(&self, at: Point<Pixels>, place: Bounds<Pixels>) -> Option<usize> {
        let (columns, rows) = self.shape();
        let (step, _) = Self::step(place.size.width, columns);
        if step <= px(0.) || !place.contains(&at) {
            return None;
        }
        let (column, row) = (((at.x - place.left()) / step) as usize, ((at.y - place.top()) / step) as usize);
        (row < rows).then(|| self.cells.get(column * rows + row).copied()).flatten().and_then(Self::kind)
    }

    /// Draw it. With `only`, everything else steps back. Without `glow`, blocks leave without one. Computers
    /// without a graphics card draw too slowly.
    pub fn draw(&self, t: Theme, only: Option<usize>, glow: bool, place: Place) -> impl IntoElement {
        let (map, (columns, rows)) = (self.clone(), self.shape());
        canvas(
            |_, _, _| {},
            move |area, (), window, _| {
                place.set(area);
                map.paint(area, &t, only, glow, window);
            },
        )
        .w_full()
        .aspect_ratio(columns as f32 / rows as f32)
    }

    fn paint(&self, area: Bounds<Pixels>, t: &Theme, only: Option<usize>, glow: bool, window: &mut Window) {
        let (columns, rows) = self.shape();
        let (step, gap) = Self::step(area.size.width, columns);
        let side = step - gap;
        let radii = Corners::all((side * 0.22).min(px(5.)));
        // Where each group starts and ends, so its colours run from one end to the other.
        let mut reach = [(usize::MAX, 0usize); 3];
        for (i, cell) in self.cells.iter().enumerate() {
            if let Some(r) = Self::kind(*cell).and_then(|k| self.groups.get(k)).and_then(|g| reach.get_mut(*g)) {
                *r = (r.0.min(i), r.1.max(i));
            }
        }
        for (i, cell) in self.cells.iter().enumerate() {
            let origin = area.origin + point(step * (i / rows) as f32, step * (i % rows) as f32);
            let mut block = Bounds::new(origin, size(side, side));
            let kind = Self::kind(*cell);
            let dim = if only.is_some() && only != kind { 0.28 } else { 1.0 };
            let color = kind.and_then(|k| self.groups.get(k)).map(|g| {
                let (first, last) = reach.get(*g).copied().unwrap_or((0, 1));
                let along = (i - first.min(i)) as f32 / (last - first.min(last)).max(1) as f32;
                let (a, b) = t.group(*g);
                mix(a, b, along * 0.86 + (i % rows) as f32 / rows as f32 * 0.14)
            });
            let empty = |window: &mut Window| outline(window, block, radii, t.free.opacity(dim), 1.5, transparent_black());
            let leaving = self.left.get(&i).map(|t| t.elapsed().as_secs_f32() / LEAVE);
            match (*cell, color, leaving) {
                (Cell::Kind(..), Some(color), Some(p)) if p < 1.0 => {
                    empty(window);
                    let fade = 1.0 - p * p;
                    let grow = side * 0.3 * (1.0 - p);
                    block.origin -= point(grow / 2., grow / 2. + side * 0.7 * p);
                    block.size = size(side + grow, side + grow);
                    if glow {
                        shine(window, block, radii, color.opacity(0.45 * fade), 18.);
                    }
                    window.paint_quad(quad(block, radii, lighter(color, 0.2).opacity(fade), px(0.), transparent_black(), BorderStyle::default()));
                }
                (Cell::Free | Cell::Gone(_), ..) | (_, _, Some(_)) => empty(window),
                (Cell::Kind(_, true), Some(color), None) => {
                    let fill = gradient(150.0, lighter(color, 0.10).opacity(dim), color.opacity(dim));
                    window.paint_quad(quad(block, radii, fill, px(0.), transparent_black(), BorderStyle::default()));
                }
                (Cell::Kind(_, false), Some(color), None) => outline(window, block, radii, color.opacity(dim), 1.5, color.opacity(0.14 * dim)),
                (Cell::Kept, ..) => outline(window, block, radii, t.kept.opacity(dim), 2., t.stay.opacity(dim)),
                _ => window.paint_quad(quad(block, radii, t.stay.opacity(dim), px(0.), transparent_black(), BorderStyle::default())),
            }
        }
    }
}

fn outline(window: &mut Window, block: Bounds<Pixels>, radii: Corners<Pixels>, color: Hsla, width: f32, inside: Hsla) {
    window.paint_quad(quad(block, radii, inside, px(width), color, BorderStyle::default()));
}

fn shine(window: &mut Window, block: Bounds<Pixels>, radii: Corners<Pixels>, color: Hsla, blur: f32) {
    let shadow = BoxShadow { color, offset: point(px(0.), px(0.)), blur_radius: px(blur), spread_radius: px(0.), inset: false };
    window.paint_drop_shadows(block, radii, &[shadow]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_finds_its_block() {
        let mut cells = vec![Cell::Stay; BLOCKS];
        cells[16 + 2] = Cell::Kind(4, true);
        let map = Map { cells: Rc::new(cells), ..Map::default() };
        let place = Bounds::new(point(px(100.), px(50.)), size(px(640.), px(320.)));
        assert_eq!(map.kind_at(point(px(125.), px(95.)), place), Some(4));
        assert_eq!(map.kind_at(point(px(105.), px(95.)), place), None);
        assert_eq!(map.kind_at(point(px(5.), px(5.)), place), None);
        assert_eq!(map.kind_at(point(px(5.), px(5.)), Bounds::default()), None);
    }

    #[test]
    fn any_disk_fills_the_map() {
        for blocks in 0..=BLOCKS {
            let map = Map { cells: Rc::new(vec![Cell::Free; blocks]), ..Map::default() };
            let (columns, rows) = map.shape();
            assert!(columns * rows >= blocks && columns * rows < blocks.max(1) + rows, "{blocks}: {columns} by {rows}");
        }
    }
}
