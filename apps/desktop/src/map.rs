//! The disk as blocks. Whatever leaves goes with a flash and a small jump.

use crate::{
    model::{Cell, Model},
    theme::{Theme, gradient, lighter, mix},
};
use bb_rules::Group;
use gpui::{BorderStyle, Bounds, BoxShadow, Corners, Hsla, IntoElement, Pixels, Point, Styled, Window, canvas, point, px, quad, size, transparent_black};
use std::{cell::Cell as Slot, collections::HashMap, rc::Rc, time::Instant};

/// The most blocks a map has.
pub const BLOCKS: usize = 512;
/// How long one block takes to leave.
pub const LEAVE: f32 = 0.55;

/// Where the map was drawn last, to tell which block the pointer is on.
pub type Place = Rc<Slot<Bounds<Pixels>>>;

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
        let step = place.size.width / columns as f32;
        if step <= px(0.) || !place.contains(&at) {
            return None;
        }
        let (column, row) = (((at.x - place.left()) / step) as usize, ((at.y - place.top()) / step) as usize);
        (row < rows).then(|| self.cells.get(column * rows + row).copied()).flatten().and_then(Self::kind)
    }

    /// Draw it. With `only`, everything else steps back. `soft` leaves out the glow, which computers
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
        let step = area.size.width / columns as f32;
        let gap = (step * 0.15).min(px(4.));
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
                        shine(window, block, radii, color.opacity(0.9 * fade), 22.);
                    }
                    window.paint_quad(quad(block, radii, lighter(color, 0.3).opacity(fade), px(0.), transparent_black(), BorderStyle::default()));
                }
                (Cell::Free | Cell::Gone(_), ..) | (_, _, Some(_)) => empty(window),
                (Cell::Kind(_, true), Some(color), None) => {
                    if glow && dim == 1.0 {
                        shine(window, block, radii, color.opacity(t.glow), 12.);
                    }
                    let fill = gradient(150.0, lighter(color, 0.22).opacity(dim), color.opacity(dim));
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
