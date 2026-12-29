//! One line of text to type in. Based on the `input` example of GPUI (Apache License 2.0).

use crate::{control::Follow, theme::Theme};
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, GlobalElementId, InspectorElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    Role, ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill, point, prelude::*, px, relative, size,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

actions!(text_input, [Backspace, Delete, Left, Right, SelectLeft, SelectRight, SelectAll, Home, End, Paste, Cut, Copy, Enter]);

pub fn keys() -> Vec<KeyBinding> {
    let here = Some("TextInput");
    vec![
        KeyBinding::new("backspace", Backspace, here),
        KeyBinding::new("delete", Delete, here),
        KeyBinding::new("left", Left, here),
        KeyBinding::new("right", Right, here),
        KeyBinding::new("shift-left", SelectLeft, here),
        KeyBinding::new("shift-right", SelectRight, here),
        KeyBinding::new("home", Home, here),
        KeyBinding::new("end", End, here),
        KeyBinding::new(main_key!("left"), Home, here),
        KeyBinding::new(main_key!("right"), End, here),
        KeyBinding::new(main_key!("a"), SelectAll, here),
        KeyBinding::new(main_key!("v"), Paste, here),
        KeyBinding::new(main_key!("c"), Copy, here),
        KeyBinding::new(main_key!("x"), Cut, here),
        KeyBinding::new("enter", Enter, here),
    ]
}

pub enum Typed {
    Changed,
    Entered,
}

pub struct Input {
    focus: FocusHandle,
    text: SharedString,
    label: SharedString,
    hint: SharedString,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    line: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    dragging: bool,
    mono: bool,
    pub theme: Theme,
}

impl EventEmitter<Typed> for Input {}

impl Focusable for Input {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Input {
    pub fn new(label: &str, hint: &str, mono: bool, theme: Theme, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            text: "".into(),
            label: label.to_owned().into(),
            hint: hint.to_owned().into(),
            selected: 0..0,
            reversed: false,
            marked: None,
            line: None,
            bounds: None,
            dragging: false,
            mono,
            theme,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text = text.to_owned().into();
        self.selected = text.len()..text.len();
        self.marked = None;
        cx.emit(Typed::Changed);
        cx.notify();
    }

    fn part(&self, range: Range<usize>) -> &str {
        self.text.get(range).unwrap_or_default()
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn move_to(&mut self, to: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected = to..to;
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn select_to(&mut self, to: usize, window: &Window, cx: &mut Context<Self>) {
        if self.reversed {
            self.selected.start = to;
        } else {
            self.selected.end = to;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn before(&self, at: usize) -> usize {
        self.text.grapheme_indices(true).rev().find_map(|(i, _)| (i < at).then_some(i)).unwrap_or(0)
    }

    fn after(&self, at: usize) -> usize {
        self.text.grapheme_indices(true).find_map(|(i, _)| (i > at).then_some(i)).unwrap_or(self.text.len())
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() { self.before(self.cursor()) } else { self.selected.start };
        self.move_to(to, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() { self.after(self.cursor()) } else { self.selected.end };
        self.move_to(to, window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            self.select_to(self.before(self.cursor()), window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            self.select_to(self.after(self.cursor()), window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace(['\n', '\r'], " "), window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.part(self.selected.clone()).to_owned()));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            self.copy(&Copy, window, cx);
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn at_point(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (self.bounds.as_ref(), self.line.as_ref()) else { return 0 };
        if self.text.is_empty() { 0 } else { line.closest_index_for_x(position.x - bounds.left()).min(self.text.len()) }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.dragging = true;
        let at = self.at_point(event.position);
        if event.modifiers.shift { self.select_to(at, window, cx) } else { self.move_to(at, window, cx) }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.dragging = false;
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.dragging {
            self.select_to(self.at_point(event.position), window, cx);
        }
    }

    fn at_16(&self, at: usize) -> usize {
        let mut seen = 0;
        self.text
            .char_indices()
            .find_map(|(i, c)| {
                let here = seen >= at;
                seen += c.len_utf16();
                here.then_some(i)
            })
            .unwrap_or(self.text.len())
    }

    fn to_16(&self, at: usize) -> usize {
        self.part(0..at).encode_utf16().count()
    }

    fn range_of_16(&self, r: &Range<usize>) -> Range<usize> {
        let (a, b) = (self.at_16(r.start), self.at_16(r.end));
        a.min(b)..b.max(a)
    }

    fn range_to_16(&self, r: &Range<usize>) -> Range<usize> {
        self.to_16(r.start)..self.to_16(r.end)
    }

    /// Put new text in, and return where it starts.
    fn put(&mut self, range: Option<Range<usize>>, new: &str, window: &mut Window, cx: &mut Context<Self>) -> usize {
        let range = range.map(|r| self.range_of_16(&r)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        self.text = format!("{}{new}{}", self.part(0..range.start), self.part(range.end..self.text.len())).into();
        self.reversed = false;
        window.notify_text_input_changed(&self.focus);
        cx.emit(Typed::Changed);
        cx.notify();
        range.start
    }
}

impl EntityInputHandler for Input {
    fn text_for_range(&mut self, range: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.range_of_16(&range);
        actual.replace(self.range_to_16(&range));
        Some(self.part(range).to_owned())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_16(&self.selected), reversed: self.reversed })
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.range_of_16(&range);
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to_16(self.text.len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_16(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, new: &str, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.put(range, new, window, cx) + new.len();
        self.selected = at..at;
        self.marked = None;
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = self.put(range, new, window, cx);
        let end = start + new.len();
        self.marked = (!new.is_empty()).then_some(start..end);
        let first = self.to_16(start);
        self.selected = selected.map_or(end..end, |s| self.range_of_16(&(first + s.start..first + s.end)));
    }

    fn bounds_for_range(&mut self, range: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let range = self.range_of_16(&range);
        let line = self.line.as_ref().filter(|l| l.text == self.text)?;
        let x = |at| bounds.left() + line.x_for_index(at);
        Some(Bounds::from_corners(point(x(range.start), bounds.top()), point(x(range.end), bounds.bottom())))
    }

    fn selection_bounds_for_range(&mut self, range: Range<usize>, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range, bounds, window, cx).into_iter().collect()
    }

    fn character_index_for_point(&mut self, at: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to_16(self.at_point(at)))
    }
}

struct Line(Entity<Input>);

struct Ready {
    /// Where the text starts. Further left than the field when the text is longer than it.
    area: Bounds<Pixels>,
    line: ShapedLine,
    cursor: PaintQuad,
    selection: Option<PaintQuad>,
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = Ready;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Ready {
        let input = self.0.read(cx);
        let style = window.text_style();
        let (text, color) = if input.text.is_empty() { (input.hint.clone(), input.theme.ink2) } else { (input.text.clone(), style.color) };
        let run = |len, marked: bool| TextRun {
            len,
            font: style.font(),
            color,
            background_color: None,
            underline: marked.then_some(UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false }),
            strikethrough: None,
        };
        let runs: Vec<TextRun> = match input.marked.clone().filter(|m| m.end <= text.len()) {
            Some(m) => [run(m.start, false), run(m.end - m.start, true), run(text.len() - m.end, false)].into_iter().filter(|r| r.len > 0).collect(),
            None => vec![run(text.len(), false)],
        };
        let line = window.text_system().shape_line(text, style.font_size.to_pixels(window.rem_size()), &runs, None);
        let along = if input.text.is_empty() { px(0.) } else { line.x_for_index(input.cursor()) };
        // Long text follows the cursor. When nobody types, its beginning says the most.
        let hidden = if input.focus.is_focused(window) { (along + px(2.) - bounds.size.width).max(px(0.)) } else { px(0.) };
        let area = Bounds::new(point(bounds.left() - hidden, bounds.top()), bounds.size);
        let x = |at| area.left() + if input.text.is_empty() { px(0.) } else { line.x_for_index(at) };
        // In front of the hint, not on its first letter.
        let back = if input.text.is_empty() { px(4.) } else { px(1.) };
        let cursor = fill(Bounds::new(point(x(input.cursor()) - back, bounds.top()), size(px(2.), bounds.size.height)), input.theme.marks[0]);
        let selection = (!input.selected.is_empty()).then(|| {
            let area = Bounds::from_corners(point(x(input.selected.start), bounds.top()), point(x(input.selected.end), bounds.bottom()));
            fill(area, input.theme.marks[0].opacity(0.35))
        });
        let focus = input.focus.clone();
        if focus.is_focused(window) && window.last_input_was_keyboard() {
            cx.default_global::<Follow>().see(&focus, bounds, window);
        }
        Ready { area, line, cursor, selection }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        ready: &mut Ready,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let has_selection = ready.selection.is_some();
        if let Some(selection) = ready.selection.take() {
            window.paint_quad(selection);
        }
        let _ = ready.line.paint(ready.area.origin, window.line_height(), gpui::TextAlign::Left, None, window, cx);
        if focus.is_focused(window) && !has_selection {
            window.paint_quad(ready.cursor.clone());
        }
        let (line, area) = (ready.line.clone(), ready.area);
        self.0.update(cx, |input, _| {
            input.line = Some(line);
            input.bounds = Some(area);
        });
    }
}

impl Render for Input {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div()
            .id("input")
            .role(Role::TextInput)
            .aria_label(self.label.clone())
            .aria_value(self.text.clone())
            .aria_placeholder(self.hint.clone())
            .key_context("TextInput")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(|this, _: &SelectLeft, w, cx| this.select_to(this.before(this.cursor()), w, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, w, cx| this.select_to(this.after(this.cursor()), w, cx)))
            .on_action(cx.listener(|this, _: &Home, w, cx| this.move_to(0, w, cx)))
            .on_action(cx.listener(|this, _: &End, w, cx| this.move_to(this.text.len(), w, cx)))
            .on_action(cx.listener(|this, _: &SelectAll, w, cx| {
                this.move_to(0, w, cx);
                this.select_to(this.text.len(), w, cx);
            }))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(|_, _: &Enter, _, cx| cx.emit(Typed::Entered)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .w_full()
            .h(px(40.))
            .px(px(14.))
            .flex()
            .items_center()
            .overflow_hidden()
            .rounded(px(10.))
            .border_1()
            .border_color(t.free)
            .bg(t.raise)
            .text_size(px(if self.mono { crate::theme::CODE } else { crate::theme::TEXT }))
            .when(self.mono, |d| d.font_family(crate::theme::MONO))
            .focus(move |s| s.border_color(t.ink))
            .child(Line(cx.entity()))
    }
}
