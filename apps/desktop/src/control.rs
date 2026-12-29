//! Anything that can be used with the keyboard. When it gets the keyboard and is out of sight, the
//! page scrolls to it.

use gpui::{
    A11ySubtreeBuilder, AnyElement, App, BorderStyle, Bounds, Div, Element, ElementId, FocusHandle, Global, GlobalElementId, Hsla, InspectorElementId,
    InteractiveElement, Interactivity, LayoutId, ParentElement, Pixels, Role, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement,
    StyleRefinement, Styled, WeakFocusHandle, Window, accesskit, div, point, px, quad, transparent_black,
};

/// Room to leave around whatever was scrolled to.
const AROUND: Pixels = px(28.);

/// The part of the page that scrolls, and what has the keyboard.
#[derive(Default)]
pub struct Follow {
    pub scroll: ScrollHandle,
    last: Option<WeakFocusHandle>,
    /// Where the control with the keyboard was drawn last.
    pub at: Bounds<Pixels>,
}

impl Global for Follow {}

pub struct Control {
    inside: Stateful<Div>,
    ink: Hsla,
    stop: bool,
    handle: Option<FocusHandle>,
}

pub fn control(id: impl Into<ElementId>, role: Role, label: impl Into<SharedString>, t: &crate::theme::Theme) -> Control {
    Control { inside: div().id(id).role(role).aria_label(label), ink: t.ink, stop: true, handle: None }
}

impl Control {
    pub fn tab_stop(mut self, stop: bool) -> Self {
        self.stop = stop;
        self
    }
}

impl Follow {
    pub fn see(&mut self, handle: &FocusHandle, at: Bounds<Pixels>, window: &mut Window) {
        self.at = at;
        let handle = Some(handle.downgrade());
        if self.last == handle {
            return;
        }
        self.last = handle;
        let (view, mut offset) = (self.scroll.bounds(), self.scroll.offset());
        if at.bottom() > view.bottom() - AROUND {
            offset.y -= at.bottom() - view.bottom() + AROUND;
        }
        if at.top() < view.top() + AROUND {
            offset.y += view.top() + AROUND - at.top();
        }
        let offset = point(offset.x, offset.y.max(-self.scroll.max_offset().y).min(px(0.)));
        if offset != self.scroll.offset() {
            self.scroll.set_offset(offset);
            window.on_next_frame(|window, _| window.refresh());
        }
    }
}

/// Keeps the handle from one frame to the next.
struct Kept(FocusHandle);

impl Element for Control {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.inside)
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inside.source_location()
    }

    fn a11y_role(&self) -> Option<accesskit::Role> {
        self.inside.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        self.inside.write_a11y_info(node);
    }

    fn a11y_synthetic_children(&mut self, prepaint: &mut Self::PrepaintState, builder: &mut A11ySubtreeBuilder) {
        Element::a11y_synthetic_children(&mut self.inside, prepaint, builder);
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        if let Some(id) = id {
            let handle = window.with_element_state(id, |kept: Option<Kept>, _| {
                let handle = kept.map_or_else(|| cx.focus_handle(), |k| k.0);
                (handle.clone(), Kept(handle))
            });
            let handle = handle.tab_stop(self.stop);
            let inside = std::mem::replace(&mut self.inside, div().id("moved"));
            self.inside = inside.track_focus(&handle);
            self.handle = Some(handle);
        }
        self.inside.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(handle) = &self.handle
            && handle.is_focused(window)
            && window.last_input_was_keyboard()
        {
            cx.default_global::<Follow>().see(handle, bounds, window);
        }
        self.inside.prepaint(id, inspector, bounds, layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inside.paint(id, inspector, bounds, layout, prepaint, window, cx);
        // A ring around whatever the keyboard is on. It goes on top, because a shadow would also fill
        // everything that can be seen through, and hide its words.
        if self.handle.as_ref().is_some_and(|h| h.is_focused(window)) && window.last_input_was_keyboard() {
            let corner = self.inside.style().corner_radii.top_left.map_or(px(0.), |r| r.to_pixels(window.rem_size()));
            let around = bounds.dilate(px(3.));
            let corner = (corner + px(3.)).min(around.size.height / 2.);
            window.paint_quad(quad(around, corner, transparent_black(), px(2.), self.ink, BorderStyle::default()));
        }
    }
}

impl Styled for Control {
    fn style(&mut self) -> &mut StyleRefinement {
        self.inside.style()
    }
}

impl InteractiveElement for Control {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.inside.interactivity()
    }
}

impl StatefulInteractiveElement for Control {}

impl ParentElement for Control {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.inside.extend(elements);
    }
}
