//! Small blocks in rows, for what is inside one folder.

use gpui::{
    App, AvailableSpace, BorderStyle, Bounds, Corners, Element, ElementId, GlobalElementId, Hsla, InspectorElementId, LayoutId, Pixels, Style, Window, point,
    px, quad, size, transparent_black,
};

/// Small blocks in rows, each as wide as what is around them, whatever that is.
pub struct Blocks(pub Vec<Hsla>);

impl Blocks {
    const STEP: f32 = 21.;
    const GAP: Pixels = px(3.);

    /// How many fit side by side, and from one to the next.
    fn fit(width: Pixels) -> (usize, Pixels) {
        let columns = (((width + Self::GAP) / px(Self::STEP)) as usize).max(1);
        (columns, (width + Self::GAP) / columns as f32)
    }
}

impl Element for Blocks {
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
