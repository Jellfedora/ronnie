//! A text field: one line of text typed (the input method's accents and dead keys included),
//! selected with the mouse or Shift, copied and pasted. It tells its owner what changed, and when
//! Enter (validate) or Escape (cancel) is pressed.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, GlobalElementId, Hsla, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, div, fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

/// What a field tells its owner.
pub enum FieldEvent {
    Changed,
    /// Enter, with whether Shift / ⌘ was held.
    Submit { shift: bool, command: bool },
    Cancel,
    /// ↑ / ↓: for lists under the field.
    Up,
    Down,
    /// Tab, for a field that completes with it (`completes_on_tab`).
    Tab,
}

pub struct Field {
    pub focus: FocusHandle,
    content: String,
    placeholder: SharedString,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    /// Where the text's line starts (left of the field when it scrolled), for the mouse and the input method.
    last_bounds: Option<Bounds<Pixels>>,
    /// How far a text wider than the field is scrolled left, the cursor kept in view.
    scroll_x: Pixels,
    selecting: bool,
    /// Shown as dots (a password).
    secret: bool,
    /// Tab is told (to complete) instead of going to the next field.
    tab_completes: bool,
}

impl EventEmitter<FieldEvent> for Field {}

impl Field {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self { focus: cx.focus_handle().tab_stop(true), content: String::new(), placeholder: placeholder.into(), selected: 0..0, reversed: false, marked: None, last_layout: None, last_bounds: None, scroll_x: px(0.), selecting: false, secret: false, tab_completes: false }
    }

    /// Tab tells the owner (FieldEvent::Tab) instead of going to the next field.
    pub fn completes_on_tab(mut self) -> Self {
        self.tab_completes = true;
        self
    }

    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    pub fn set_secret(&mut self, secret: bool, cx: &mut Context<Self>) {
        self.secret = secret;
        cx.notify();
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// Replaces the text, all of it selected (typing replaces it).
    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.content = text.into().replace(['\n', '\r'], " ");
        self.selected = 0..self.content.len();
        self.reversed = false;
        self.marked = None;
        cx.notify();
    }

    /// Selects bytes `range` of the text (clamped to char boundaries).
    pub fn select_range(&mut self, range: std::ops::Range<usize>) {
        let fix = |mut i: usize| {
            i = i.min(self.content.len());
            while !self.content.is_char_boundary(i) {
                i -= 1;
            }
            i
        };
        self.selected = fix(range.start)..fix(range.end);
        self.reversed = false;
    }

    /// The selection (bytes).
    pub fn selection(&self) -> std::ops::Range<usize> {
        self.selected.clone()
    }

    pub fn set_placeholder(&mut self, text: impl Into<SharedString>) {
        self.placeholder = text.into();
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.reversed {
            self.selected.start = offset;
        } else {
            self.selected.end = offset;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        cx.notify();
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).find_map(|(i, _)| (i > offset).then_some(i)).unwrap_or(self.content.len())
    }

    /// The start of the word before `offset` (⌥ ← / Ctrl+←).
    fn previous_word(&self, offset: usize) -> usize {
        let before = &self.content[..offset];
        let trimmed = before.trim_end();
        trimmed.rfind(|c: char| c.is_whitespace() || "/.-_".contains(c)).map_or(0, |i| i + 1)
    }

    fn next_word(&self, offset: usize) -> usize {
        let after = &self.content[offset..];
        let skip = after.len() - after.trim_start().len();
        let rest = &after[skip..];
        offset + skip + rest.find(|c: char| c.is_whitespace() || "/.-_".contains(c)).unwrap_or(rest.len())
    }

    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let text = text.replace(['\n', '\r'], " ");
        self.content.replace_range(range.clone(), &text);
        let at = range.start + text.len();
        self.selected = at..at;
        self.reversed = false;
        self.marked = None;
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let mac = cfg!(target_os = "macos");
        let command = if mac { m.platform } else { m.control };
        let word = if mac { m.alt } else { m.control };
        let handled = match k.key.as_str() {
            "enter" => {
                cx.emit(FieldEvent::Submit { shift: m.shift, command });
                true
            }
            "escape" => {
                cx.emit(FieldEvent::Cancel);
                true
            }
            "up" => {
                cx.emit(FieldEvent::Up);
                true
            }
            "down" => {
                cx.emit(FieldEvent::Down);
                true
            }
            // The next field of the dialog (or the one before, with Shift).
            "tab" if !command && !m.shift && self.tab_completes => {
                cx.emit(FieldEvent::Tab);
                true
            }
            "tab" if !command => {
                if m.shift {
                    window.focus_prev();
                } else {
                    window.focus_next();
                }
                true
            }
            "backspace" => {
                if self.selected.is_empty() {
                    let to = if command && mac { 0 } else if word { self.previous_word(self.cursor()) } else { self.previous_boundary(self.cursor()) };
                    self.selected = to..self.cursor();
                }
                self.replace(self.selected.clone(), "", cx);
                true
            }
            "delete" => {
                if self.selected.is_empty() {
                    let to = if word { self.next_word(self.cursor()) } else { self.next_boundary(self.cursor()) };
                    self.selected = self.cursor()..to;
                }
                self.replace(self.selected.clone(), "", cx);
                true
            }
            "left" | "right" | "home" | "end" => {
                let left = k.key == "left";
                let to = match k.key.as_str() {
                    "home" => 0,
                    "end" => self.content.len(),
                    _ if command && mac => {
                        if left {
                            0
                        } else {
                            self.content.len()
                        }
                    }
                    _ if word => {
                        if left {
                            self.previous_word(self.cursor())
                        } else {
                            self.next_word(self.cursor())
                        }
                    }
                    _ if !m.shift && !self.selected.is_empty() => {
                        if left {
                            self.selected.start
                        } else {
                            self.selected.end
                        }
                    }
                    _ => {
                        if left {
                            self.previous_boundary(self.cursor())
                        } else {
                            self.next_boundary(self.cursor())
                        }
                    }
                };
                if m.shift { self.select_to(to, cx) } else { self.move_to(to, cx) }
                true
            }
            "a" if command => {
                self.selected = 0..self.content.len();
                self.reversed = false;
                cx.notify();
                true
            }
            "c" | "x" if command && (mac || m.shift || !self.selected.is_empty()) => {
                if !self.selected.is_empty() && !self.secret {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected.clone()].to_owned()));
                    if k.key == "x" {
                        self.replace(self.selected.clone(), "", cx);
                    }
                }
                true
            }
            "v" if command => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.replace(self.selected.clone(), &text, cx);
                }
                true
            }
            _ => false,
        };
        let _ = window;
        if handled {
            cx.stop_propagation();
        }
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref()) else { return 0 };
        if self.content.is_empty() || position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        let shown = line.closest_index_for_x(position.x - bounds.left());
        if self.secret {
            // A dot per character in the layout.
            return self.content.char_indices().nth(shown / '•'.len_utf8()).map_or(self.content.len(), |(i, _)| i);
        }
        shown.min(self.content.len())
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        self.selecting = true;
        let at = self.index_at(ev.position);
        if ev.click_count >= 2 {
            self.selected = self.previous_word(at)..self.next_word(at);
            self.reversed = false;
            cx.notify();
        } else if ev.modifiers.shift {
            self.select_to(at, cx);
        } else {
            self.move_to(at, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            self.select_to(self.index_at(ev.position), cx);
        }
    }

    fn to_utf16(&self, offset: usize) -> usize {
        self.content[..offset.min(self.content.len())].encode_utf16().count()
    }

    fn from_utf16(&self, offset: usize) -> usize {
        let mut count = 0;
        for (i, c) in self.content.char_indices() {
            if count >= offset {
                return i;
            }
            count += c.len_utf16();
        }
        self.content.len()
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.from_utf16(r.start)..self.from_utf16(r.end)
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.to_utf16(r.start)..self.to_utf16(r.end)
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(&mut self, range: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.range_from_utf16(&range);
        actual.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_owned())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selected), reversed: self.reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let range = range.as_ref().map(|r| self.range_from_utf16(r)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        self.replace(range, text, cx);
    }

    fn replace_and_mark_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        let range = range.as_ref().map(|r| self.range_from_utf16(r)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        self.content.replace_range(range.clone(), text);
        self.marked = (!text.is_empty()).then(|| range.start..range.start + text.len());
        self.selected = selected.as_ref().map(|r| self.range_from_utf16(r)).map(|r| r.start + range.start..r.end + range.start).unwrap_or_else(|| range.start + text.len()..range.start + text.len());
        cx.notify();
    }

    fn bounds_for_range(&mut self, range: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let line = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range);
        Some(Bounds::from_corners(point(bounds.left() + line.x_for_index(range.start), bounds.top()), point(bounds.left() + line.x_for_index(range.end), bounds.bottom())))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let local = self.last_bounds?.localize(&p)?;
        let line = self.last_layout.as_ref()?;
        let i = line.index_for_x(p.x - local.x)?;
        Some(self.to_utf16(i))
    }
}

/// The line of text itself, with its cursor and selection.
struct FieldText {
    field: Entity<Field>,
    accent: Hsla,
    muted: Hsla,
}

struct Prepaint {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    scroll: Pixels,
    /// « … », shown in place of the start of a text scrolled out of a field without focus.
    ellipsis: Option<ShapedLine>,
}

impl IntoElement for FieldText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for FieldText {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Prepaint {
        let field = self.field.read(cx);
        let style = window.text_style();
        let shown: String = if field.secret { "•".repeat(field.content.chars().count()) } else { field.content.clone() };
        let (text, color): (SharedString, Hsla) = if shown.is_empty() { (field.placeholder.clone(), self.muted) } else { (shown.into(), style.color) };
        let run = TextRun { len: text.len(), font: style.font(), color, background_color: None, underline: None, strikethrough: None };
        let runs = match field.marked.as_ref().filter(|_| !field.secret && !field.content.is_empty()) {
            Some(m) => vec![
                TextRun { len: m.start, ..run.clone() },
                TextRun { len: m.end - m.start, underline: Some(UnderlineStyle { color: Some(color), thickness: px(1.0), wavy: false }), ..run.clone() },
                TextRun { len: text.len() - m.end, ..run },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect(),
            None => vec![run],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let ellipsis_run = TextRun { len: "…".len(), font: style.font(), color: self.muted, background_color: None, underline: None, strikethrough: None };
        let line = window.text_system().shape_line(text, font_size, &runs, None);
        let ellipsis = Some(window.text_system().shape_line("…".into(), font_size, &[ellipsis_run], None));
        let index = |i: usize| if field.secret { field.content[..i.min(field.content.len())].chars().count() * '•'.len_utf8() } else { i };
        // Wider than the field: scrolled so the cursor (the moving end of a selection) stays in view.
        let room = (bounds.size.width - px(2.)).max(px(0.));
        let caret = if field.content.is_empty() { px(0.) } else { line.x_for_index(index(field.cursor())) };
        let mut scroll = field.scroll_x;
        if caret - scroll > room {
            scroll = caret - room;
        }
        if caret < scroll {
            scroll = caret;
        }
        scroll = scroll.min((line.width - room).max(px(0.))).max(px(0.));
        let bounds = Bounds::new(point(bounds.left() - scroll, bounds.top()), size(bounds.size.width + scroll, bounds.size.height));
        let (selection, cursor) = if field.selected.is_empty() {
            let x = if field.content.is_empty() { px(0.) } else { line.x_for_index(index(field.cursor())) };
            (None, Some(fill(Bounds::new(point(bounds.left() + x, bounds.top()), size(px(2.), bounds.size.height)), self.accent)))
        } else {
            let a = line.x_for_index(index(field.selected.start));
            let b = line.x_for_index(index(field.selected.end));
            (Some(fill(Bounds::from_corners(point(bounds.left() + a, bounds.top()), point(bounds.left() + b, bounds.bottom())), Hsla { a: 0.35, ..self.accent })), None)
        };
        self.field.update(cx, |f, _| f.scroll_x = scroll);
        Prepaint { line: Some(line), cursor, selection, scroll, ellipsis }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), prepaint: &mut Prepaint, window: &mut Window, cx: &mut App) {
        let focus = self.field.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.field.clone()), cx);
        let Some(line) = prepaint.line.take() else { return };
        // The line from where it starts, cut at the field's edges.
        let start = Bounds::new(point(bounds.left() - prepaint.scroll, bounds.top()), size(bounds.size.width + prepaint.scroll, bounds.size.height));
        // Scrolled, without focus: « … » then the text from its first whole letter, not a letter cut in half.
        let mut shown = bounds;
        if prepaint.scroll > px(0.)
            && !focus.is_focused(window)
            && let Some(ellipsis) = prepaint.ellipsis.take()
        {
            let from = prepaint.scroll + ellipsis.width + px(2.);
            let x = line.text.char_indices().map(|(i, _)| line.x_for_index(i)).find(|x| *x >= from).unwrap_or(line.width);
            let cut = (start.left() + x).min(bounds.right());
            shown = Bounds::from_corners(point(cut, bounds.top()), bounds.bottom_right());
            let _ = ellipsis.paint(bounds.origin, window.line_height(), window, cx);
        }
        let bounds = shown;
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            // The selection shows in the field being typed in only.
            if let Some(selection) = prepaint.selection.take().filter(|_| focus.is_focused(window)) {
                window.paint_quad(selection);
            }
            let _ = line.paint(start.origin, window.line_height(), window, cx);
            if focus.is_focused(window)
                && let Some(cursor) = prepaint.cursor.take()
            {
                window.paint_quad(cursor);
            }
        });
        self.field.update(cx, |f, _| {
            f.last_layout = Some(line);
            f.last_bounds = Some(start);
        });
    }
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = cx.global::<super::Look>();
        let (accent, muted) = (look.glass.accent, look.glass.muted);
        div()
            .flex()
            .w_full()
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(FieldText { field: cx.entity(), accent, muted })
    }
}
