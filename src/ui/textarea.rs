//! A text area: several lines of text, wrapped to its width, typed (the input method included),
//! selected with the mouse or the keyboard, copied, pasted, undone. It scrolls by itself and keeps
//! the cursor in view. Optional colors (`highlight`) for code.

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, GlobalElementId, Hsla, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollWheelEvent, SharedString, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, div, fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

pub enum AreaEvent {
    Changed,
    /// An image pasted (the clipboard held no text): as a PNG, for whoever wants it.
    PastedImage(Vec<u8>),
    /// ⌘ Enter (Ctrl+Enter elsewhere).
    Submit,
    Cancel,
}

/// Colors for parts of the text: byte ranges and their color.
pub type Highlight = Box<dyn Fn(&str) -> Vec<(Range<usize>, Hsla)>>;

pub struct TextArea {
    pub focus: FocusHandle,
    text: String,
    placeholder: SharedString,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    undo: Vec<(String, Range<usize>)>,
    redo: Vec<(String, Range<usize>)>,
    last_edit: Option<Instant>,
    /// Each paragraph laid out last frame: where it starts in the text, its lines, its top.
    layout: Vec<(usize, WrappedLine, Pixels)>,
    bounds: Option<Bounds<Pixels>>,
    line_height: Pixels,
    scroll: Pixels,
    content_height: Pixels,
    selecting: bool,
    /// Where Up and Down aim, across lines of different lengths.
    goal_x: Option<Pixels>,
    pub highlight: Option<Highlight>,
    pub mono: bool,
    /// Grows with its text between these numbers of lines (otherwise it fills its parent).
    pub auto_height: Option<(usize, usize)>,
    pub read_only: bool,
    /// Enter sends (`AreaEvent::Submit`), Shift+Enter (or Alt+Enter) starts a new line: a chat's box.
    pub enter_submits: bool,
    reveal: bool,
}

impl EventEmitter<AreaEvent> for TextArea {}

impl TextArea {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: String::new(),
            placeholder: placeholder.into(),
            selected: 0..0,
            reversed: false,
            marked: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            layout: Vec::new(),
            bounds: None,
            line_height: px(20.),
            scroll: px(0.),
            content_height: px(0.),
            selecting: false,
            goal_x: None,
            highlight: None,
            mono: false,
            auto_height: None,
            read_only: false,
            enter_submits: false,
            reveal: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replaces all the text (not undoable), the cursor at its start.
    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.text = text.into();
        self.selected = 0..0;
        self.reversed = false;
        self.marked = None;
        self.undo.clear();
        self.redo.clear();
        self.scroll = px(0.);
        cx.notify();
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected = 0..self.text.len();
        self.reversed = false;
        cx.notify();
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.reversed = false;
        self.reveal = true;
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
        self.reveal = true;
        cx.notify();
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.text.grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.text.grapheme_indices(true).find_map(|(i, _)| (i > offset).then_some(i)).unwrap_or(self.text.len())
    }

    fn previous_word(&self, offset: usize) -> usize {
        let before = &self.text[..offset];
        let trimmed = before.trim_end();
        trimmed.rfind(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(0, |i| i + trimmed[i..].chars().next().map_or(1, char::len_utf8))
    }

    fn next_word(&self, offset: usize) -> usize {
        let after = &self.text[offset..];
        let skip = after.len() - after.trim_start().len();
        let rest = &after[skip..];
        offset + skip + rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len()).max(rest.chars().next().map_or(0, char::len_utf8).min(rest.len()))
    }

    fn line_start(&self, offset: usize) -> usize {
        self.text[..offset].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self, offset: usize) -> usize {
        self.text[offset..].find('\n').map_or(self.text.len(), |i| offset + i)
    }

    /// Replaces `range` with `text`, undoably (typing in a row makes one step).
    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let typing = text.chars().count() == 1 && range.is_empty() && self.last_edit.is_some_and(|t| t.elapsed() < Duration::from_millis(800));
        if !typing {
            self.undo.push((self.text.clone(), self.selected.clone()));
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_edit = Some(Instant::now());
        self.text.replace_range(range.clone(), text);
        let at = range.start + text.len();
        self.selected = at..at;
        self.reversed = false;
        self.marked = None;
        self.goal_x = None;
        self.reveal = true;
        cx.emit(AreaEvent::Changed);
        cx.notify();
    }

    fn undo_step(&mut self, redo: bool, cx: &mut Context<Self>) {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let Some((text, selected)) = from.pop() else { return };
        to.push((std::mem::replace(&mut self.text, text), self.selected.clone()));
        self.selected = selected.start.min(self.text.len())..selected.end.min(self.text.len());
        self.last_edit = None;
        self.reveal = true;
        cx.emit(AreaEvent::Changed);
        cx.notify();
    }

    /// Where index `i` is drawn, from the top of the text (not scrolled).
    fn position(&self, i: usize) -> Option<Point<Pixels>> {
        let (start, line, top) = self.layout.iter().rev().find(|(start, _, _)| *start <= i)?;
        let p = line.position_for_index(i - start, self.line_height)?;
        Some(point(p.x, p.y + *top))
    }

    /// The index under a point of the text (not scrolled).
    fn index_at(&self, p: Point<Pixels>) -> usize {
        let Some((start, line, top)) = self.layout.iter().rev().find(|(_, _, top)| *top <= p.y).or_else(|| self.layout.first()) else { return 0 };
        let local = point(p.x.max(px(0.)), (p.y - *top).max(px(0.)));
        let i = match line.closest_index_for_position(local, self.line_height) {
            Ok(i) | Err(i) => i,
        };
        (start + i).min(self.text.len())
    }

    /// The index a line above (`up`) or below the cursor, at the column aimed for.
    fn vertical(&mut self, up: bool) -> usize {
        let Some(p) = self.position(self.cursor()) else { return self.cursor() };
        let x = *self.goal_x.get_or_insert(p.x);
        let y = if up { p.y - self.line_height / 2. } else { p.y + self.line_height * 1.5 };
        if y < px(0.) {
            return 0;
        }
        if y > self.content_height {
            return self.text.len();
        }
        self.index_at(point(x, y))
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let mac = cfg!(target_os = "macos");
        let command = if mac { m.platform } else { m.control };
        let word = if mac { m.alt } else { m.control };
        let keep_goal = matches!(k.key.as_str(), "up" | "down" | "pageup" | "pagedown");
        if !keep_goal {
            self.goal_x = None;
        }
        let moved = |this: &mut Self, to: usize, cx: &mut Context<Self>| if m.shift { this.select_to(to, cx) } else { this.move_to(to, cx) };
        let handled = match k.key.as_str() {
            "enter" if command || (self.enter_submits && !m.shift && !m.alt) => {
                cx.emit(AreaEvent::Submit);
                true
            }
            "enter" => {
                // The new line keeps the indentation of the one it splits.
                let start = self.line_start(self.cursor());
                let indent: String = self.text[start..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
                self.replace(self.selected.clone(), &format!("\n{indent}"), cx);
                true
            }
            "escape" => {
                cx.emit(AreaEvent::Cancel);
                true
            }
            "tab" => {
                self.replace(self.selected.clone(), "\t", cx);
                true
            }
            "backspace" => {
                if self.selected.is_empty() {
                    let c = self.cursor();
                    let to = if command && mac { self.line_start(c) } else if word { self.previous_word(c) } else { self.previous_boundary(c) };
                    self.selected = to..c;
                }
                self.replace(self.selected.clone(), "", cx);
                true
            }
            "delete" => {
                if self.selected.is_empty() {
                    let c = self.cursor();
                    let to = if word { self.next_word(c) } else { self.next_boundary(c) };
                    self.selected = c..to;
                }
                self.replace(self.selected.clone(), "", cx);
                true
            }
            "left" | "right" => {
                let left = k.key == "left";
                let c = self.cursor();
                let to = if command && mac {
                    if left { self.line_start(c) } else { self.line_end(c) }
                } else if word {
                    if left { self.previous_word(c) } else { self.next_word(c) }
                } else if !m.shift && !self.selected.is_empty() {
                    if left { self.selected.start } else { self.selected.end }
                } else if left {
                    self.previous_boundary(c)
                } else {
                    self.next_boundary(c)
                };
                moved(self, to, cx);
                true
            }
            "up" | "down" => {
                let to = if command && mac {
                    if k.key == "up" { 0 } else { self.text.len() }
                } else {
                    self.vertical(k.key == "up")
                };
                moved(self, to, cx);
                true
            }
            "pageup" | "pagedown" => {
                let rows = self.bounds.map_or(10.0, |b| (b.size.height / self.line_height).floor().max(1.0)) as usize;
                let mut to = self.cursor();
                for _ in 0..rows {
                    self.selected = to..to;
                    to = self.vertical(k.key == "pageup");
                }
                moved(self, to, cx);
                true
            }
            "home" => {
                let to = if command { 0 } else { self.line_start(self.cursor()) };
                moved(self, to, cx);
                true
            }
            "end" => {
                let to = if command { self.text.len() } else { self.line_end(self.cursor()) };
                moved(self, to, cx);
                true
            }
            "a" if command => {
                self.select_all(cx);
                true
            }
            "z" if command => {
                self.undo_step(m.shift, cx);
                true
            }
            "y" if command && !mac => {
                self.undo_step(true, cx);
                true
            }
            "c" | "x" if command && (mac || !self.selected.is_empty() || m.shift) => {
                if !self.selected.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selected.clone()].to_owned()));
                    if k.key == "x" {
                        self.replace(self.selected.clone(), "", cx);
                    }
                }
                true
            }
            "v" if command => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.replace(self.selected.clone(), &text.replace("\r\n", "\n"), cx);
                } else if let Some(png) = clipboard_png() {
                    cx.emit(AreaEvent::PastedImage(png));
                }
                true
            }
            _ => false,
        };
        if handled {
            cx.stop_propagation();
        }
    }

    fn local(&self, p: Point<Pixels>) -> Point<Pixels> {
        let origin = self.bounds.map_or(point(px(0.), px(0.)), |b| b.origin);
        point(p.x - origin.x, p.y - origin.y + self.scroll)
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        self.selecting = true;
        self.goal_x = None;
        let at = self.index_at(self.local(ev.position));
        match ev.click_count {
            2 => {
                self.selected = self.previous_word(self.next_boundary(at).min(at + 1).max(at))..self.next_word(at);
                self.reversed = false;
                cx.notify();
            }
            n if n >= 3 => {
                self.selected = self.line_start(at)..(self.line_end(at) + 1).min(self.text.len());
                self.reversed = false;
                cx.notify();
            }
            _ if ev.modifiers.shift => self.select_to(at, cx),
            _ => self.move_to(at, cx),
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            let at = self.index_at(self.local(ev.position));
            self.select_to(at, cx);
        }
    }

    fn on_scroll(&mut self, ev: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let dy = match ev.delta {
            ScrollDelta::Pixels(p) => p.y,
            ScrollDelta::Lines(l) => self.line_height * l.y,
        };
        let visible = self.bounds.map_or(px(0.), |b| b.size.height);
        let max = (self.content_height - visible).max(px(0.));
        let scroll = (self.scroll - dy).clamp(px(0.), max);
        if scroll != self.scroll {
            self.scroll = scroll;
            cx.notify();
            cx.stop_propagation();
        }
    }

    fn to_utf16(&self, offset: usize) -> usize {
        self.text[..offset.min(self.text.len())].encode_utf16().count()
    }

    fn from_utf16(&self, offset: usize) -> usize {
        let mut count = 0;
        for (i, c) in self.text.char_indices() {
            if count >= offset {
                return i;
            }
            count += c.len_utf16();
        }
        self.text.len()
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.from_utf16(r.start)..self.from_utf16(r.end)
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.to_utf16(r.start)..self.to_utf16(r.end)
    }
}

impl EntityInputHandler for TextArea {
    fn text_for_range(&mut self, range: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.range_from_utf16(&range);
        actual.replace(self.range_to_utf16(&range));
        Some(self.text[range].to_owned())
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
        if self.read_only {
            return;
        }
        let range = range.as_ref().map(|r| self.range_from_utf16(r)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        self.text.replace_range(range.clone(), text);
        self.marked = (!text.is_empty()).then(|| range.start..range.start + text.len());
        self.selected = selected.as_ref().map(|r| self.range_from_utf16(r)).map(|r| r.start + range.start..r.end + range.start).unwrap_or_else(|| range.start + text.len()..range.start + text.len());
        cx.notify();
    }

    fn bounds_for_range(&mut self, range: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range);
        let a = self.position(range.start)?;
        let b = self.position(range.end).unwrap_or(a);
        let top = bounds.origin.y - self.scroll;
        Some(Bounds::from_corners(point(bounds.left() + a.x, top + a.y), point(bounds.left() + b.x, top + b.y + self.line_height)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to_utf16(self.index_at(self.local(p))))
    }
}

/// The text itself: its paragraphs wrapped, the selection, the cursor.
struct AreaText {
    area: Entity<TextArea>,
    accent: Hsla,
    muted: Hsla,
}

struct Prepaint {
    lines: Vec<(usize, WrappedLine, Pixels)>,
    selection: Vec<Bounds<Pixels>>,
    cursor: Option<Bounds<Pixels>>,
    placeholder: Option<WrappedLine>,
}

impl IntoElement for AreaText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

/// The text laid out at `width`: each paragraph (between new lines), where it starts, its top.
fn shape(area: &TextArea, width: Pixels, color: Hsla, window: &mut Window) -> (Vec<(usize, WrappedLine, Pixels)>, Pixels) {
    let style = window.text_style();
    let mut font = style.font();
    if area.mono {
        font.family = crate::ui::pane::mono_font().into();
    }
    let font_size = style.font_size.to_pixels(window.rem_size());
    let line_height = area.line_height;
    let colors = area.highlight.as_ref().map(|h| h(&area.text)).unwrap_or_default();
    let mut out = Vec::new();
    let mut y = px(0.);
    let mut start = 0;
    for para in area.text.split('\n') {
        let end = start + para.len();
        // The colors over this paragraph, as runs.
        let mut runs = Vec::new();
        let mut at = start;
        let push = |runs: &mut Vec<TextRun>, len: usize, color: Hsla, underline: bool| {
            if len > 0 {
                runs.push(TextRun { len, font: font.clone(), color, background_color: None, underline: underline.then_some(UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false }), strikethrough: None });
            }
        };
        for (r, c) in colors.iter().filter(|(r, _)| r.end > start && r.start < end) {
            let s = r.start.max(start);
            if s > at {
                push(&mut runs, s - at, color, false);
            }
            let e = r.end.min(end);
            if e > s.max(at) {
                push(&mut runs, e - s.max(at), *c, false);
                at = e;
            }
        }
        push(&mut runs, end - at, color, false);
        // The input method's text, underlined.
        if let Some(m) = area.marked.as_ref().filter(|m| m.start >= start && m.end <= end) {
            let mut split = Vec::new();
            let mut pos = start;
            for run in runs {
                let (rs, re) = (pos, pos + run.len);
                for (a, b, u) in [(rs, m.start.clamp(rs, re), false), (m.start.clamp(rs, re), m.end.clamp(rs, re), true), (m.end.clamp(rs, re), re, false)] {
                    if b > a {
                        split.push(TextRun { len: b - a, underline: u.then_some(UnderlineStyle { color: Some(run.color), thickness: px(1.), wavy: false }), ..run.clone() });
                    }
                }
                pos = re;
            }
            runs = split;
        }
        let text: SharedString = if para.is_empty() { " ".into() } else { para.to_owned().into() };
        if para.is_empty() {
            runs = vec![TextRun { len: 1, font: font.clone(), color, background_color: None, underline: None, strikethrough: None }];
        }
        let line = window.text_system().shape_text(text, font_size, &runs, Some(width), None).ok().and_then(|mut v| (!v.is_empty()).then(|| v.remove(0)));
        let line = line.unwrap_or_default();
        let h = line.size(line_height).height.max(line_height);
        out.push((start, line, y));
        y += h;
        start = end + 1;
    }
    (out, y)
}

impl Element for AreaText {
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
        let auto = self.area.read(cx).auto_height;
        match auto {
            None => {
                style.size.height = relative(1.).into();
                (window.request_layout(style, [], cx), ())
            }
            Some((min, max)) => {
                let area = self.area.clone();
                let lh = window.line_height();
                let id = window.request_measured_layout(style, move |known, available, window, cx| {
                    let width = known.width.or(match available.width {
                        gpui::AvailableSpace::Definite(w) => Some(w),
                        _ => None,
                    });
                    let width = width.unwrap_or(px(300.));
                    let color = window.text_style().color;
                    let height = area.update(cx, |a, _| {
                        a.line_height = lh;
                        shape(a, width, color, window).1
                    });
                    size(width, height.clamp(lh * min as f32, lh * max as f32))
                });
                (id, ())
            }
        }
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Prepaint {
        let color = window.text_style().color;
        let lh = window.line_height();
        let (lines, height) = self.area.update(cx, |a, _| {
            a.line_height = lh;
            shape(a, bounds.size.width, color, window)
        });
        self.area.update(cx, |a, _| {
            a.layout = lines.clone();
            a.content_height = height;
            a.bounds = Some(bounds);
            let max = (height - bounds.size.height).max(px(0.));
            // The cursor kept in view after a move or an edit.
            if a.reveal {
                a.reveal = false;
                if let Some(p) = a.position(a.cursor()) {
                    if p.y < a.scroll {
                        a.scroll = p.y;
                    } else if p.y + lh > a.scroll + bounds.size.height {
                        a.scroll = p.y + lh - bounds.size.height;
                    }
                }
            }
            a.scroll = a.scroll.clamp(px(0.), max);
        });
        let area = self.area.read(cx);
        let top = bounds.origin.y - area.scroll;
        let at = |p: Point<Pixels>| point(bounds.origin.x + p.x, top + p.y);
        let mut selection = Vec::new();
        let mut cursor = None;
        if area.selected.is_empty() {
            if let Some(p) = area.position(area.cursor()) {
                cursor = Some(Bounds::new(at(p), size(px(2.), lh)));
            }
        } else if let (Some(a), Some(b)) = (area.position(area.selected.start), area.position(area.selected.end)) {
            if a.y == b.y {
                selection.push(Bounds::from_corners(at(a), at(point(b.x, b.y + lh))));
            } else {
                let right = bounds.size.width;
                selection.push(Bounds::from_corners(at(a), at(point(right, a.y + lh))));
                if b.y > a.y + lh {
                    selection.push(Bounds::from_corners(at(point(px(0.), a.y + lh)), at(point(right, b.y))));
                }
                selection.push(Bounds::from_corners(at(point(px(0.), b.y)), at(point(b.x, b.y + lh))));
            }
        }
        let placeholder = (area.text.is_empty() && !area.placeholder.is_empty()).then(|| {
            let style = window.text_style();
            let font_size = style.font_size.to_pixels(window.rem_size());
            let run = TextRun { len: area.placeholder.len(), font: style.font(), color: self.muted, background_color: None, underline: None, strikethrough: None };
            window.text_system().shape_text(area.placeholder.clone(), font_size, &[run], Some(bounds.size.width), None).ok().and_then(|mut v| (!v.is_empty()).then(|| v.remove(0))).unwrap_or_default()
        });
        Prepaint { lines, selection, cursor, placeholder }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), prepaint: &mut Prepaint, window: &mut Window, cx: &mut App) {
        let (focus, scroll, lh) = {
            let a = self.area.read(cx);
            (a.focus.clone(), a.scroll, a.line_height)
        };
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.area.clone()), cx);
        let accent = self.accent;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for b in &prepaint.selection {
                window.paint_quad(fill(*b, Hsla { a: 0.3, ..accent }));
            }
            let top = bounds.origin.y - scroll;
            if let Some(p) = &prepaint.placeholder {
                let _ = p.paint(bounds.origin, lh, TextAlign::Left, Some(bounds), window, cx);
            }
            for (_, line, y) in &prepaint.lines {
                let y = top + *y;
                if y + line.size(lh).height < bounds.top() || y > bounds.bottom() {
                    continue;
                }
                let _ = line.paint(point(bounds.origin.x, y), lh, TextAlign::Left, Some(bounds), window, cx);
            }
            if focus.is_focused(window)
                && let Some(c) = prepaint.cursor
            {
                window.paint_quad(fill(c, accent));
            }
        });
    }
}

impl Render for TextArea {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = cx.global::<super::Look>();
        let (accent, muted) = (look.glass.accent, look.glass.muted);
        div()
            .flex()
            .w_full()
            .when(self.auto_height.is_none(), |d| d.h_full())
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .when(self.mono, |d| d.font_family(super::pane::mono_font()))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll_wheel(cx.listener(Self::on_scroll))
            .child(AreaText { area: cx.entity(), accent, muted })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn words_and_lines() {
        // The pure helpers, through a minimal area (no window needed).
        let text = "hello wide_world\n  second line";
        let start = |o: usize| text[..o].rfind('\n').map_or(0, |i| i + 1);
        assert_eq!(start(20), 17);
        assert_eq!(start(3), 0);
    }
}

/// The image the clipboard holds (a screenshot), as a PNG.
fn clipboard_png() -> Option<Vec<u8>> {
    let image = arboard::Clipboard::new().ok()?.get_image().ok()?;
    let rgba = image::RgbaImage::from_raw(image.width as u32, image.height as u32, image.bytes.into_owned())?;
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(rgba).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(png)
}
