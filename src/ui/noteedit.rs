//! A note's Markdown, edited as it is rendered (see `crate::notes::live`): the lines being edited show
//! their marks, dimmed; the others are rendered, their marks hidden and drawn instead (bullets, task
//! circles to tick, quote bars, rules, blocks of code, images, file chips). Tables stay tables: a
//! click edits a cell in place, ⇥ / Return / ↑ ↓ / Esc move through them and out. Typed with the input
//! method, selected with the mouse or the keyboard, undone. Used by the notes, and by the tracking's
//! descriptions (`titled` false, no images).

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, Corners, CursorStyle, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Font, FontStyle, FontWeight, GlobalElementId, Hsla,
    KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Point, RenderImage, ScrollDelta, ScrollWheelEvent, SharedString, StrikethroughStyle, Style, Subscription, TextAlign,
    TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, div, fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

use super::field::{Field, FieldEvent};
use crate::notes::live::{self, Bg, Deco, Live, Piece, Tint};
use crate::notes::{self, CellMove, Format, Moved, Prefix, TableOp, md};

pub enum NoteEvent {
    Changed,
    /// A link, an image or a file to open.
    Open(String),
    /// A file's chip right-clicked: its address, where.
    FileMenu(String, Point<Pixels>),
    /// A table's cell right-clicked: the table, the row, the column, the table's columns, where.
    CellMenu(usize, usize, usize, usize, Point<Pixels>),
    /// The text right-clicked: cut, copy, paste, select all.
    TextMenu(Point<Pixels>),
    /// An image pasted (`paste_png`): put in the text as `![image](track-files/<id>)`; its id and PNG.
    Pasted(String, Vec<u8>),
}

/// A table's cell being edited, in its own field (rows count without the |---| line, the headings 0).
struct CellEdit {
    table: usize,
    row: usize,
    col: usize,
    field: Entity<Field>,
    _sub: Subscription,
    /// The note's text was kept for undoing at its first change.
    saved: bool,
}

/// A line as laid out last frame.
struct Laid {
    src: Range<usize>,
    top: Pixels,
    height: Pixels,
    lead: Pixels,
    row_h: Pixels,
    line: WrappedLine,
    /// The text it shows: pieces of the note's (where each starts in what is shown, in the note, and
    /// its length).
    map: Vec<(usize, usize, usize)>,
    /// Shows no text (a table's row, a hidden fence, a rule…).
    blank: bool,
}

/// An image shown in notes: decoded (BGRA) and its size, or unreadable.
type Img = Option<(Arc<RenderImage>, (f32, f32))>;

pub struct NoteEditor {
    pub focus: FocusHandle,
    text: String,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    undo: Vec<(String, Range<usize>)>,
    redo: Vec<(String, Range<usize>)>,
    last_edit: Option<Instant>,
    /// Shown as Markdown (no line rendered).
    pub raw: bool,
    /// Its first line is a title (a note).
    pub titled: bool,
    pub read_only: bool,
    /// Above the text: the note's date, centered.
    pub header: Option<SharedString>,
    pub placeholder: SharedString,
    /// Said when an image can't be read, and its tooltip.
    pub image_missing: SharedString,
    /// A box of a form or a page (the tracking's descriptions): small margins, as high as its text
    /// (at least `min_lines` lines), never scrolled.
    pub compact: bool,
    pub min_lines: usize,
    /// Read only, its boxes may still be ticked (the text changed: `Changed`).
    pub tickable: bool,
    /// Where images not on this computer come from (`track-files/<id>`): None while not read yet.
    pub image_source: Option<std::rc::Rc<dyn Fn(&str) -> Option<Vec<u8>>>>,
    /// An image pasted is told (`Pasted`) rather than kept with the notes.
    pub paste_png: bool,
    /// The folder of the file shown (a Markdown file opened in a tab): its images' relative paths start there.
    pub base_dir: Option<std::path::PathBuf>,
    /// The height the text took last frame (compact).
    auto_h: Pixels,
    layout: Vec<Laid>,
    live: Live,
    bounds: Option<Bounds<Pixels>>,
    /// Where the text column starts, from the left of the element, and its width.
    column_x: Pixels,
    column_w: Pixels,
    text_top: Pixels,
    scroll: Pixels,
    content_height: Pixels,
    selecting: bool,
    goal_x: Option<Pixels>,
    reveal: bool,
    images: HashMap<String, Img>,
    cell: Option<CellEdit>,
    /// Where things were drawn last frame (from the element's top left, not scrolled): the tables'
    /// cells (and their table's columns), the tasks' circles, the links, the images, the files' chips.
    cells: Vec<((usize, usize, usize), Bounds<Pixels>, usize)>,
    tasks: Vec<(Bounds<Pixels>, usize)>,
    links: Vec<(Bounds<Pixels>, String)>,
    pictures: Vec<(Bounds<Pixels>, String, usize)>,
    chips: Vec<(Bounds<Pixels>, String)>,
    over_link: bool,
    /// The pointer over a picture.
    over_picture: bool,
}

impl EventEmitter<NoteEvent> for NoteEditor {}

const PAD: f32 = 28.0;
const COLUMN_W: f32 = 720.0;

impl NoteEditor {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: String::new(),
            selected: 0..0,
            reversed: false,
            marked: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            raw: false,
            titled: true,
            read_only: false,
            header: None,
            placeholder: SharedString::default(),
            image_missing: SharedString::default(),
            compact: false,
            min_lines: 1,
            tickable: false,
            image_source: None,
            paste_png: false,
            base_dir: None,
            auto_h: px(40.),
            layout: Vec::new(),
            live: Live::default(),
            bounds: None,
            column_x: px(0.),
            column_w: px(COLUMN_W),
            text_top: px(0.),
            scroll: px(0.),
            content_height: px(0.),
            selecting: false,
            goal_x: None,
            reveal: false,
            images: HashMap::new(),
            cell: None,
            cells: Vec::new(),
            tasks: Vec::new(),
            links: Vec::new(),
            pictures: Vec::new(),
            chips: Vec::new(),
            over_link: false,
            over_picture: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    fn pad(&self) -> f32 {
        if self.compact { 10.0 } else { PAD }
    }

    /// A compact box: a description being written in a form, or shown in a page (`read_only`).
    pub fn compact(cx: &mut Context<Self>, text: &str, read_only: bool, placeholder: &str) -> Self {
        let mut e = Self::new(cx);
        e.compact = true;
        e.titled = false;
        e.read_only = read_only;
        e.tickable = read_only;
        e.paste_png = true;
        e.min_lines = if read_only { 1 } else { 5 };
        e.placeholder = placeholder.to_owned().into();
        e.text = text.to_owned();
        e
    }

    /// Replaces all the text (not undoable), the cursor at its end when `end`.
    pub fn set_text(&mut self, text: impl Into<String>, end: bool, cx: &mut Context<Self>) {
        self.text = text.into();
        let at = if end { self.text.len() } else { 0 };
        self.selected = at..at;
        self.reversed = false;
        self.marked = None;
        self.undo.clear();
        self.redo.clear();
        self.scroll = px(0.);
        self.cell = None;
        cx.notify();
    }

    /// The text changed elsewhere (the same note in another window, Claude): taken, the cursor kept
    /// where it can be.
    pub fn sync_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.text == text {
            return;
        }
        self.undo.push((std::mem::replace(&mut self.text, text.to_owned()), self.selected.clone()));
        let fix = |i: usize, s: &str| {
            let mut i = i.min(s.len());
            while !s.is_char_boundary(i) {
                i -= 1;
            }
            i
        };
        self.selected = fix(self.selected.start, &self.text)..fix(self.selected.end, &self.text);
        self.marked = None;
        cx.notify();
    }

    /// Whether the keyboard is in the note (its text or a cell).
    pub fn editing(&self, window: &Window, cx: &App) -> bool {
        self.focus.is_focused(window) || self.cell.as_ref().is_some_and(|c| c.field.read(cx).focus.is_focused(window))
    }

    pub fn focus_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cell = None;
        window.focus(&self.focus);
        self.reveal = true;
        cx.notify();
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn chars(&self, byte: usize) -> usize {
        self.text[..byte.min(self.text.len())].chars().count()
    }

    fn byte(&self, chars: usize) -> usize {
        md::byte_of(&self.text, chars)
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
        let trimmed = self.text[..offset].trim_end();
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

    fn save_undo(&mut self) {
        self.undo.push((self.text.clone(), self.selected.clone()));
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Replaces `range` with `text`, undoably (typing in a row makes one step).
    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let typing = text.chars().count() == 1 && range.is_empty() && self.last_edit.is_some_and(|t| t.elapsed() < Duration::from_millis(800));
        if !typing {
            self.save_undo();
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
        cx.emit(NoteEvent::Changed);
        cx.notify();
    }

    /// The whole text changed by `edit` (given the selection in characters, returning the new one),
    /// undoably.
    fn edit_chars(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut String, Range<usize>) -> Range<usize>) {
        if self.read_only {
            return;
        }
        let before = self.text.clone();
        let sel = self.chars(self.selected.start)..self.chars(self.selected.end);
        let mut text = self.text.clone();
        let new = edit(&mut text, sel);
        if text == before && new.start == self.chars(self.selected.start) && new.end == self.chars(self.selected.end) {
            return;
        }
        self.save_undo();
        self.last_edit = None;
        self.text = text;
        self.selected = self.byte(new.start)..self.byte(new.end);
        self.reversed = false;
        self.marked = None;
        self.reveal = true;
        if self.text != before {
            cx.emit(NoteEvent::Changed);
        }
        cx.notify();
    }

    fn undo_step(&mut self, redo: bool, cx: &mut Context<Self>) {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let Some((text, selected)) = from.pop() else { return };
        to.push((std::mem::replace(&mut self.text, text), self.selected.clone()));
        self.selected = selected.start.min(self.text.len())..selected.end.min(self.text.len());
        self.last_edit = None;
        self.reveal = true;
        self.cell = None;
        cx.emit(NoteEvent::Changed);
        cx.notify();
    }

    /// The cursor put at byte `at`, the text focused (a debug hook).
    pub fn debug_cursor(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let at = at.min(self.text.len());
        self.selected = at..at;
        self.focus_text(window, cx);
    }

    /// Text typed (a debug hook), as the input method gives it.
    pub fn debug_type(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        EntityInputHandler::replace_text_in_range(self, None, text, window, cx);
    }

    /// A key pressed (a debug hook): "enter", "tab", "cmd-b"…
    pub fn debug_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(keystroke) = gpui::Keystroke::parse(key) {
            self.on_key_down(&KeyDownEvent { keystroke, is_held: false }, window, cx);
        }
    }

    /// A table's cell edited (a debug hook).
    pub fn debug_cell(&mut self, table: usize, row: usize, col: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.open_cell(table, row, col, window, cx);
    }

    /// Whether some text is selected.
    pub fn has_selection(&self) -> bool {
        !self.selected.is_empty()
    }

    /// Cut, copy, paste, select all (the text's menu).
    pub fn edit_op(&mut self, op: super::code::EditOp, window: &mut Window, cx: &mut Context<Self>) {
        use super::code::EditOp;
        window.focus(&self.focus);
        match op {
            EditOp::Cut | EditOp::Copy => {
                if !self.selected.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selected.clone()].to_owned()));
                    if matches!(op, EditOp::Cut) {
                        self.replace(self.selected.clone(), "", cx);
                    }
                }
            }
            EditOp::Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()).filter(|t| !t.is_empty()) {
                    self.replace(self.selected.clone(), &text.replace("\r\n", "\n"), cx);
                } else if !self.read_only {
                    self.paste_image(window, cx);
                }
            }
            EditOp::SelectAll => {
                self.selected = 0..self.text.len();
                self.reversed = false;
                cx.notify();
            }
        }
    }

    /// A button of the toolbar (or ⌘ B, ⌘ I) on the selection, or on the cell being edited.
    pub fn format(&mut self, format: Format, link_text: &str, column: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some(cell) = self.cell.as_ref() {
            let (table, row) = (cell.table, cell.row);
            let field = cell.field.clone();
            let (value, sel) = {
                let f = field.read(cx);
                let s = f.text().to_owned();
                let r = f.selection();
                let ch = |b: usize| s[..b.min(s.len())].chars().count();
                (s.clone(), ch(r.start)..ch(r.end))
            };
            let mut value = value;
            let new = match format {
                Format::Bold => md::wrap(&mut value, sel, "**"),
                Format::Italic => md::wrap(&mut value, sel, "*"),
                Format::Strike => md::wrap(&mut value, sel, "~~"),
                Format::Code => md::wrap(&mut value, sel, "`"),
                Format::Link => md::link(&mut value, sel, link_text),
                Format::Table => return self.table_op(table, TableOp::RowBelow(row), window, cx),
                _ => return,
            };
            field.update(cx, |f, cx| {
                f.set_text(value.clone(), cx);
                f.select_range(md::byte_of(&value, new.start)..md::byte_of(&value, new.end));
            });
            self.cell_changed(cx);
            return;
        }
        self.edit_chars(cx, |text, sel| match format {
            Format::Heading => {
                let c = md::toggle_prefix(text, sel.start, Prefix::Heading);
                c..c
            }
            Format::Bullet => md::prefix_lines(text, sel, Prefix::Bullet),
            Format::Numbered => md::prefix_lines(text, sel, Prefix::Numbered),
            Format::Check => md::prefix_lines(text, sel, Prefix::Check),
            Format::Quote => md::prefix_lines(text, sel, Prefix::Quote),
            Format::Bold => md::wrap(text, sel, "**"),
            Format::Italic => md::wrap(text, sel, "*"),
            Format::Strike => md::wrap(text, sel, "~~"),
            Format::Code => md::wrap(text, sel, "`"),
            Format::Link => md::link(text, sel, link_text),
            Format::Rule => {
                let (_, after) = md::insert_block(text, sel.end, "---");
                after..after
            }
            Format::Table => md::table(text, sel.end, column),
            Format::Image | Format::Attach => sel,
        });
        window.focus(&self.focus);
    }

    /// Files put in the note at the cursor (their Markdown): images on lines of their own, the other
    /// files as links in the text.
    pub fn insert_files(&mut self, items: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        if items.is_empty() {
            return;
        }
        self.cell = None;
        self.edit_chars(cx, |text, sel| {
            let mut cursor = sel.end.min(text.chars().count());
            for md_text in &items {
                cursor = if md_text.starts_with('!') { md::insert_block(text, cursor, md_text).1 } else { md::insert_inline(text, cursor, md_text) };
            }
            cursor..cursor
        });
        window.focus(&self.focus);
    }

    /// A row or a column added or deleted (a cell's menu, the toolbar).
    pub fn table_op(&mut self, table: usize, op: TableOp, window: &mut Window, cx: &mut Context<Self>) {
        let editing = self.cell.as_ref().filter(|c| c.table == table).map(|c| (c.row, c.col));
        let mut text = self.text.clone();
        let Ok(next) = notes::table_op(&mut text, table, op, editing) else { return };
        self.save_undo();
        self.text = text;
        cx.emit(NoteEvent::Changed);
        match next {
            Some((row, col)) => self.open_cell(table, row, col, window, cx),
            None => self.cell = None,
        }
        cx.notify();
    }

    /// Edits a table's cell, in place.
    fn open_cell(&mut self, table: usize, row: usize, col: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let value = notes::cell_text(&self.text, table, row, col);
        let field = cx.new(|cx| {
            let mut f = Field::new("", cx);
            f.set_text(value, cx);
            f
        });
        let sub = cx.subscribe_in(&field, window, |this: &mut Self, _, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Changed => this.cell_changed(cx),
            FieldEvent::Submit { .. } => this.move_cell(CellMove::Below, window, cx),
            FieldEvent::Cancel => this.move_cell(CellMove::Out, window, cx),
            FieldEvent::Up => this.move_cell(CellMove::Up, window, cx),
            FieldEvent::Down => this.move_cell(CellMove::Down, window, cx),
            FieldEvent::Tab => this.move_cell(CellMove::Next, window, cx),
        });
        window.focus(&field.read(cx).focus);
        self.cell = Some(CellEdit { table, row, col, field, _sub: sub, saved: false });
        cx.notify();
    }

    /// The cell's text written in the note's table.
    fn cell_changed(&mut self, cx: &mut Context<Self>) {
        let Some(cell) = self.cell.as_mut() else { return };
        let value = cell.field.read(cx).text().to_owned();
        let (table, row, col) = (cell.table, cell.row, cell.col);
        let mut text = self.text.clone();
        if notes::set_cell(&mut text, table, row, col, &value) {
            if !std::mem::replace(&mut cell.saved, true) {
                self.undo.push((self.text.clone(), self.selected.clone()));
                self.redo.clear();
            }
            self.text = text;
            cx.emit(NoteEvent::Changed);
            cx.notify();
        }
    }

    /// The cell edited moved, or out of the table into the note's text.
    fn move_cell(&mut self, moved: CellMove, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cell) = self.cell.as_ref() else { return };
        let (table, row, col) = (cell.table, cell.row, cell.col);
        let mut text = self.text.clone();
        let Some(to) = notes::move_cell(&mut text, table, row, col, moved) else { return };
        if text != self.text {
            self.save_undo();
            self.text = text;
            cx.emit(NoteEvent::Changed);
        }
        match to {
            Moved::Cell(row, col) => self.open_cell(table, row, col, window, cx),
            Moved::Out(at) => {
                self.cell = None;
                let at = self.byte(at);
                self.selected = at..at;
                self.focus_text(window, cx);
            }
        }
        cx.notify();
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let mac = cfg!(target_os = "macos");
        let command = if mac { m.platform } else { m.control };
        let word = if mac { m.alt } else { m.control };
        if !matches!(k.key.as_str(), "up" | "down" | "pageup" | "pagedown") {
            self.goal_x = None;
        }
        let moved = |this: &mut Self, to: usize, cx: &mut Context<Self>| if m.shift { this.select_to(to, cx) } else { this.move_to(to, cx) };
        let handled = match k.key.as_str() {
            "enter" if !command => {
                self.replace(self.selected.clone(), "\n", cx);
                // In a list, the next item started (or the list ended on an empty one).
                let c = self.chars(self.cursor());
                let mut text = self.text.clone();
                if let Some(to) = md::continue_list(&mut text, c) {
                    self.text = text;
                    let at = self.byte(to);
                    self.selected = at..at;
                    cx.emit(NoteEvent::Changed);
                }
                true
            }
            "tab" if !command => {
                let c = self.chars(self.cursor());
                let mut text = self.text.clone();
                // In a table shown as Markdown: the next cell (or the one before).
                if let Some(cell) = md::next_cell(&mut text, c, m.shift) {
                    if text != self.text {
                        self.save_undo();
                        self.text = text;
                        cx.emit(NoteEvent::Changed);
                    }
                    self.selected = self.byte(cell.start)..self.byte(cell.end);
                    self.reveal = true;
                    cx.notify();
                } else if !m.shift {
                    self.replace(self.selected.clone(), "\t", cx);
                }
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
                let up = k.key == "up";
                let to = if command && mac {
                    if up { 0 } else { self.text.len() }
                } else {
                    // Into a table drawn as one: its nearest cell edited.
                    if let Some(cell) = self.table_next_to(up) {
                        self.open_cell(cell.0, cell.1, 0, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    self.vertical(up)
                };
                moved(self, to, cx);
                true
            }
            "pageup" | "pagedown" => {
                let rows = self.bounds.map_or(10.0, |b| (b.size.height / px(22.5)).floor().max(1.0)) as usize;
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
                self.selected = 0..self.text.len();
                self.reversed = false;
                cx.notify();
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
            "c" | "x" if command => {
                if !self.selected.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selected.clone()].to_owned()));
                    if k.key == "x" {
                        self.replace(self.selected.clone(), "", cx);
                    }
                }
                true
            }
            "v" if command => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()).filter(|t| !t.is_empty()) {
                    self.replace(self.selected.clone(), &text.replace("\r\n", "\n"), cx);
                } else if !self.read_only {
                    // An image, and no text: kept with the notes, put in the note.
                    self.paste_image(window, cx);
                }
                true
            }
            _ => false,
        };
        if handled {
            cx.stop_propagation();
            // Rendered, a table is edited cell by cell: the cursor coming into one opens its cell.
            if !self.raw
                && self.cell.is_none()
                && self.selected.is_empty()
                && let Some((table, row, col)) = md::cell_at(&self.text, self.cursor())
            {
                self.open_cell(table, row, col, window, cx);
            }
        }
    }

    fn paste_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(mut clipboard) = arboard::Clipboard::new() else { return };
        let Ok(image) = clipboard.get_image() else { return };
        if self.paste_png {
            let Some(rgba) = image::RgbaImage::from_raw(image.width as u32, image.height as u32, image.bytes.into_owned()) else { return };
            let mut png = Vec::new();
            if image::DynamicImage::ImageRgba8(rgba).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).is_err() {
                return;
            }
            let file = uuid::Uuid::new_v4().to_string();
            if let Some(img) = decode(&png) {
                self.images.insert(format!("{}{file}", crate::track::FILES_PREFIX), Some(img));
            }
            self.insert_files(vec![format!("![image]({}{file})", crate::track::FILES_PREFIX)], window, cx);
            cx.emit(NoteEvent::Pasted(file, png));
            return;
        }
        if let Ok(md) = md::save_image(image) {
            self.insert_files(vec![md], window, cx);
        }
    }

    /// The table right above (`up`) or below the cursor's line, when it is drawn as one: its index and
    /// the row to edit.
    fn table_next_to(&self, up: bool) -> Option<(usize, usize)> {
        let c = self.cursor();
        let k = self.layout.iter().position(|l| l.src.start <= c && c <= l.src.end)?;
        // Only from the first or the last row of a line that wraps.
        let p = self.position(c)?;
        let l = &self.layout[k];
        let edge = if up { p.y < l.top + l.row_h } else { p.y + l.row_h >= l.top + l.height - px(1.) };
        if !edge {
            return None;
        }
        let other = if up { k.checked_sub(1)? } else { k + 1 };
        let at = self.layout.get(other)?.src.start;
        if !self.layout[other].blank {
            return None;
        }
        let (table, row, _) = md::cell_at(&self.text, at)?;
        let rows = live::table_rows(&self.text, table)?.len();
        // From below: its last row.
        Some((table, if up { rows.saturating_sub(1).max(row) } else { 0 }))
    }

    /// Where byte `i` is drawn, from the top of the text column (not scrolled).
    fn position(&self, i: usize) -> Option<Point<Pixels>> {
        let l = self.layout.iter().find(|l| l.src.start <= i && i <= l.src.end).or_else(|| self.layout.last())?;
        let shown = shown_of(&l.map, i);
        let p = l.line.position_for_index(shown, l.row_h).unwrap_or_default();
        Some(point(l.lead + p.x, l.top + p.y))
    }

    /// The row height at byte `i`.
    fn row_h(&self, i: usize) -> Pixels {
        self.layout.iter().find(|l| l.src.start <= i && i <= l.src.end).map_or(px(22.5), |l| l.row_h)
    }

    /// The byte under a point of the text column (not scrolled).
    fn index_at(&self, p: Point<Pixels>) -> usize {
        let Some(l) = self.layout.iter().rev().find(|l| l.top <= p.y).or_else(|| self.layout.first()) else { return 0 };
        if l.blank {
            return l.src.start;
        }
        let local = point((p.x - l.lead).max(px(0.)), (p.y - l.top).clamp(px(0.), (l.height - px(1.)).max(px(0.))));
        let i = match l.line.closest_index_for_position(local, l.row_h) {
            Ok(i) | Err(i) => i,
        };
        source_of(&l.map, i, l.src.clone()).min(self.text.len())
    }

    fn vertical(&mut self, up: bool) -> usize {
        let c = self.cursor();
        let Some(p) = self.position(c) else { return c };
        let h = self.row_h(c);
        let x = *self.goal_x.get_or_insert(p.x);
        let y = if up { p.y - px(2.) } else { p.y + h + px(2.) };
        if y < px(0.) {
            return 0;
        }
        if y > self.content_height {
            return self.text.len();
        }
        // Past a blank line (a table, a rule): to the line beyond it.
        let mut at = self.index_at(point(x, y));
        if let Some(l) = self.layout.iter().find(|l| l.blank && l.src.start <= at && at <= l.src.end) {
            let k = self.layout.iter().position(|o| o.src.start == l.src.start).unwrap_or(0);
            let next = if up { k.checked_sub(1) } else { Some(k + 1) };
            if let Some(o) = next.and_then(|n| self.layout.get(n)) {
                at = self.index_at(point(x, if up { o.top + o.height - px(2.) } else { o.top + px(2.) }));
            }
        }
        at
    }

    /// A point of the window in the text column (not scrolled).
    fn local(&self, p: Point<Pixels>) -> Point<Pixels> {
        let origin = self.bounds.map_or(point(px(0.), px(0.)), |b| b.origin);
        point(p.x - origin.x - self.column_x, p.y - origin.y - self.text_top + self.scroll)
    }

    /// A point of the window from the element's top left, not scrolled (the drawings' places).
    fn in_element(&self, p: Point<Pixels>) -> Point<Pixels> {
        let origin = self.bounds.map_or(point(px(0.), px(0.)), |b| b.origin);
        point(p.x - origin.x, p.y - origin.y + self.scroll)
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.in_element(ev.position);
        if ev.button == MouseButton::Right {
            if let Some((url, _)) = self.chips.iter().find(|(b, _)| b.contains(&at)).map(|(_, u)| (u.clone(), ())) {
                cx.emit(NoteEvent::FileMenu(url, ev.position));
                cx.stop_propagation();
            } else if let Some(((t, r, c), _, cols)) = self.cells.iter().find(|(_, b, _)| b.contains(&at)).cloned() {
                if !self.read_only {
                    cx.emit(NoteEvent::CellMenu(t, r, c, cols, ev.position));
                }
                cx.stop_propagation();
            } else {
                cx.emit(NoteEvent::TextMenu(ev.position));
                cx.stop_propagation();
            }
            return;
        }
        if let Some((_, mark)) = self.tasks.iter().find(|(b, _)| b.contains(&at)).copied() {
            if (!self.read_only || self.tickable) && mark < self.text.len() {
                let ticked = self.text.as_bytes()[mark] != b' ';
                let keep = self.selected.clone();
                if self.read_only {
                    self.text.replace_range(mark..mark + 1, if ticked { " " } else { "x" });
                    cx.emit(NoteEvent::Changed);
                    cx.notify();
                } else {
                    self.replace(mark..mark + 1, if ticked { " " } else { "x" }, cx);
                }
                self.selected = keep;
            }
            return;
        }
        if let Some((_, src, end)) = self.pictures.iter().find(|(b, ..)| b.contains(&at)).cloned() {
            if ev.click_count >= 2 {
                cx.emit(NoteEvent::Open(src));
            } else if !self.read_only {
                window.focus(&self.focus);
                self.move_to(end, cx);
            }
            return;
        }
        if let Some(url) = self.chips.iter().chain(self.links.iter()).find(|(b, _)| b.contains(&at)).map(|(_, u)| u.clone()) {
            cx.emit(NoteEvent::Open(url));
            return;
        }
        if let Some(((t, r, c), ..)) = self.cells.iter().find(|(_, b, _)| b.contains(&at)).cloned() {
            self.open_cell(t, r, c, window, cx);
            return;
        }
        self.cell = None;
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
            return;
        }
        let at = self.in_element(ev.position);
        let over = self.links.iter().chain(self.chips.iter()).any(|(b, _)| b.contains(&at)) || self.tasks.iter().any(|(b, _)| b.contains(&at));
        let picture = self.pictures.iter().any(|(b, ..)| b.contains(&at));
        if (over, picture) != (self.over_link, self.over_picture) {
            (self.over_link, self.over_picture) = (over, picture);
            cx.notify();
        }
    }

    fn on_scroll(&mut self, ev: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let dy = match ev.delta {
            ScrollDelta::Pixels(p) => p.y,
            ScrollDelta::Lines(l) => px(22.5) * l.y,
        };
        let visible = self.bounds.map_or(px(0.), |b| b.size.height);
        let max = (self.text_top + self.content_height + px(self.pad()) - visible).max(px(0.));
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

    /// The images the note shows, read once.
    fn load_images(&mut self) {
        for line in self.text.lines() {
            let Some(src) = md::image_src(line) else { continue };
            if self.images.contains_key(src) {
                continue;
            }
            if let Some(source) = &self.image_source
                && src.starts_with(crate::track::FILES_PREFIX)
            {
                // Not read yet: asked again next frame.
                if let Some(bytes) = source(src) {
                    self.images.insert(src.to_owned(), decode(&bytes));
                }
                continue;
            }
            let relative = || {
                let base = self.base_dir.as_ref()?;
                (!src.contains("://") && !std::path::Path::new(src).is_absolute()).then(|| base.join(src.replace("%20", " ")))
            };
            let img = md::resolve(src).or_else(relative).and_then(|p| std::fs::read(p).ok()).and_then(|b| decode(&b));
            self.images.insert(src.to_owned(), img);
        }
    }
}

/// Where the byte `i` of the note is in what a line shows (a hidden mark: where the text after it starts).
fn shown_of(map: &[(usize, usize, usize)], i: usize) -> usize {
    for &(shown, src, len) in map {
        if i < src {
            return shown;
        }
        if i <= src + len {
            return shown + (i - src);
        }
    }
    map.last().map_or(0, |&(shown, _, len)| shown + len)
}

/// The byte of the note at index `i` of what a line shows.
fn source_of(map: &[(usize, usize, usize)], i: usize, line: Range<usize>) -> usize {
    for &(shown, src, len) in map {
        if i < shown {
            return src;
        }
        if i <= shown + len {
            return src + (i - shown);
        }
    }
    map.last().map_or(line.start, |&(_, src, len)| src + len).max(line.start).min(line.end)
}

/// An image's pixels as GPUI draws them (BGRA), and its size (at most 2400 points a side).
fn decode(bytes: &[u8]) -> Img {
    let image = image::load_from_memory(bytes).ok()?;
    let size = (image.width() as f32, image.height() as f32);
    let image = if image.width().max(image.height()) > 2400 { image.thumbnail(2400, 2400) } else { image };
    let mut rgba = image.to_rgba8();
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some((Arc::new(RenderImage::new([image::Frame::new(rgba)])), size))
}

impl EntityInputHandler for NoteEditor {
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
        let h = self.row_h(range.start);
        let left = bounds.left() + self.column_x;
        let top = bounds.origin.y + self.text_top - self.scroll;
        Some(Bounds::from_corners(point(left + a.x, top + a.y), point(left + b.x, top + b.y + h)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to_utf16(self.index_at(self.local(p))))
    }
}

/// The colors the drawing takes from the theme.
#[derive(Clone, Copy)]
struct Colors {
    text: Hsla,
    muted: Hsla,
    accent: Hsla,
    code: Hsla,
    hover: Hsla,
    block: Hsla,
    line: Hsla,
    on_accent: Hsla,
}

impl Colors {
    fn tint(&self, t: Tint) -> Hsla {
        match t {
            Tint::Text => self.text,
            Tint::Muted => self.muted,
            Tint::Dim => Hsla { a: self.muted.a * 0.8, ..self.muted },
            Tint::Accent => self.accent,
            Tint::Code => self.code,
        }
    }
}

fn font(style: &live::Style) -> Font {
    let mut f = gpui::font(if style.mono { super::pane::mono_font() } else { crate::ui::ui_font() });
    if style.bold {
        f.weight = FontWeight::BOLD;
    }
    if style.italic {
        f.style = FontStyle::Italic;
    }
    f
}

/// A line's pieces as GPUI shapes them: what it shows, its runs, and where each piece comes from.
fn shown_text(text: &str, pieces: &[Piece], colors: &Colors) -> (String, Vec<TextRun>, Vec<(usize, usize, usize)>) {
    let mut shown = String::new();
    let mut runs: Vec<TextRun> = Vec::new();
    let mut map = Vec::new();
    let mut gap = 0.0;
    for p in pieces {
        match p {
            Piece::Gap(w) => gap += w,
            Piece::Text(r, s) if s.hidden => {
                let _ = r;
            }
            Piece::Text(r, s) => {
                let color = colors.tint(s.tint);
                if gap > 0.0 {
                    let n = ((gap / (s.size * 0.28)).round() as usize).max(1);
                    shown.push_str(&" ".repeat(n));
                    runs.push(TextRun { len: n, font: font(s), color, background_color: None, underline: None, strikethrough: None });
                    gap = 0.0;
                }
                map.push((shown.len(), r.start, r.len()));
                shown.push_str(&text[r.clone()]);
                let background_color = match s.bg {
                    Bg::None => None,
                    Bg::Inline => Some(colors.hover),
                    Bg::Block => Some(colors.block),
                };
                runs.push(TextRun {
                    len: r.len(),
                    font: font(s),
                    color,
                    background_color,
                    underline: s.underline.then_some(UnderlineStyle { color: Some(Hsla { a: color.a * 0.6, ..color }), thickness: px(1.), wavy: false }),
                    strikethrough: s.strike.then_some(StrikethroughStyle { color: Some(color), thickness: px(1.) }),
                });
            }
        }
    }
    (shown, runs, map)
}

/// The note drawn: its lines, the selection, the cursor, and what stands for the hidden marks.
struct NoteText {
    editor: Entity<NoteEditor>,
    colors: Colors,
}

struct Prepaint {
    cursor: Option<Bounds<Pixels>>,
    selection: Vec<Bounds<Pixels>>,
    header: Option<WrappedLine>,
    placeholder: Option<WrappedLine>,
    /// Tables' texts: where, and the line.
    cell_texts: Vec<(Bounds<Pixels>, gpui::ShapedLine)>,
    missing: Vec<(Bounds<Pixels>, gpui::ShapedLine)>,
}

impl IntoElement for NoteText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for NoteText {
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
        let e = self.editor.read(cx);
        style.size.height = if e.compact { e.auto_h.into() } else { relative(1.).into() };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Prepaint {
        let colors = self.colors;
        let focused = self.editor.read(cx).focus.is_focused(window);
        self.editor.update(cx, |e, _| e.load_images());
        let e = self.editor.read(cx);
        let pad = e.pad();
        let column_w = (bounds.size.width - px(2. * pad)).min(px(if e.compact { 4000. } else { COLUMN_W })).max(px(60.));
        let column_x = if e.compact { px(pad) } else { (bounds.size.width - column_w) / 2. };
        let header_h = if e.header.is_some() { px(40.) } else { px(pad) };
        let active = (focused && !e.read_only).then(|| e.selected.clone());
        let live = live::live(&e.text, active, e.raw, e.titled);
        let ts = window.text_system().clone();
        let shape = |s: String, size: f32, runs: &[TextRun], width: Pixels| ts.shape_text(s.into(), px(size), runs, Some(width), None).ok().and_then(|mut v| (!v.is_empty()).then(|| v.remove(0))).unwrap_or_default();
        let mut laid = Vec::with_capacity(live.lines.len());
        let mut y = px(0.);
        for l in &live.lines {
            let (mut shown, mut runs, map) = shown_text(&e.text, &l.pieces, &colors);
            if shown.is_empty() {
                shown.push(' ');
                runs = vec![TextRun { len: 1, font: gpui::font(crate::ui::ui_font()), color: colors.text, background_color: None, underline: None, strikethrough: None }];
            }
            let lead = px(l.lead);
            let line = shape(shown, l.size, &runs, column_w - lead);
            let row_h = px(l.row_h);
            let rows = line.wrap_boundaries().len() + 1;
            let mut height = l.fixed.map_or(row_h * rows as f32, px);
            if let Some((src, top)) = &l.image {
                let (w, h) = e.images.get(src).and_then(|i| i.as_ref()).map_or((f32::from(column_w).min(320.), 44.), |(_, s)| live::fit(*s, f32::from(column_w)));
                let _ = w;
                height = px(top + h + 16.);
            }
            let blank = l.fixed.is_some() || (l.image.is_some() && l.blank());
            laid.push(Laid { src: l.src.clone(), top: y, height, lead, row_h, line, map, blank });
            y += height;
        }
        let content_height = y;
        let placeholder = (e.text.is_empty() && !e.placeholder.is_empty()).then(|| {
            let run = TextRun { len: e.placeholder.len(), font: gpui::font(crate::ui::ui_font()), color: colors.muted, background_color: None, underline: None, strikethrough: None };
            shape(e.placeholder.to_string(), live::BODY, &[run], column_w)
        });
        let header = e.header.clone().map(|h| {
            let run = TextRun { len: h.len(), font: gpui::font(crate::ui::ui_font()), color: colors.muted, background_color: None, underline: None, strikethrough: None };
            shape(h.to_string(), 12.0, &[run], column_w)
        });
        self.editor.update(cx, |e, _| {
            e.layout = laid;
            e.live = live;
            e.bounds = Some(bounds);
            e.column_x = column_x;
            e.column_w = column_w;
            e.text_top = header_h;
            e.content_height = content_height;
            let visible = bounds.size.height;
            let max = (header_h + content_height + px(pad) - visible).max(px(0.));
            if e.compact {
                let min = px(live::BODY * 1.5 * e.min_lines as f32);
                let want = header_h + content_height.max(min) + px(pad);
                if (want - e.auto_h).abs() > px(0.5) {
                    e.auto_h = want;
                    window.refresh();
                }
            }
            if e.reveal {
                e.reveal = false;
                if let Some(p) = e.position(e.cursor()) {
                    let h = e.row_h(e.cursor());
                    let top = header_h + p.y;
                    if top < e.scroll {
                        e.scroll = (top - px(8.)).max(px(0.));
                    } else if top + h > e.scroll + visible {
                        e.scroll = top + h + px(8.) - visible;
                    }
                }
            }
            e.scroll = e.scroll.clamp(px(0.), max);
        });

        // The drawings over the text, and where they are.
        let e = self.editor.read(cx);
        let origin = point(bounds.origin.x + column_x, bounds.origin.y + header_h - e.scroll);
        let to_el = |b: Bounds<Pixels>| Bounds::new(point(b.origin.x - bounds.origin.x, b.origin.y - bounds.origin.y + e.scroll), b.size);
        let at = |p: Point<Pixels>| point(origin.x + p.x, origin.y + p.y);
        let mut cursor = None;
        let mut selection = Vec::new();
        if e.selected.is_empty() {
            if let Some(p) = e.position(e.cursor()) {
                cursor = Some(Bounds::new(at(p), size(px(2.), e.row_h(e.cursor()))));
            }
        } else {
            for l in e.layout.iter().filter(|l| l.src.start <= e.selected.end && e.selected.start <= l.src.end && !l.blank) {
                let a = e.selected.start.max(l.src.start);
                let b = e.selected.end.min(l.src.end);
                let (Some(pa), Some(pb)) = (e.position(a), e.position(b)) else { continue };
                let right = if e.selected.end > l.src.end { column_w } else { pb.x };
                if pa.y == pb.y {
                    selection.push(Bounds::from_corners(at(pa), at(point(right.max(pa.x + px(4.)), pa.y + l.row_h))));
                } else {
                    selection.push(Bounds::from_corners(at(pa), at(point(column_w, pa.y + l.row_h))));
                    if pb.y > pa.y + l.row_h {
                        selection.push(Bounds::from_corners(at(point(l.lead, pa.y + l.row_h)), at(point(column_w, pb.y))));
                    }
                    selection.push(Bounds::from_corners(at(point(l.lead, pb.y)), at(point(right, pb.y + l.row_h))));
                }
            }
        }
        let mut cells = Vec::new();
        let mut tasks = Vec::new();
        let mut links = Vec::new();
        let mut pictures = Vec::new();
        let mut chips = Vec::new();
        let mut cell_texts = Vec::new();
        let mut missing = Vec::new();
        let line_top = |i: usize| e.layout.iter().find(|l| l.src.start <= i && i <= l.src.end).map(|l| (l.top, l.height));
        for deco in &e.live.decos {
            match deco {
                Deco::Task { at: a, mark, .. } => {
                    if let Some(p) = e.position(*a) {
                        let h = e.row_h(*a);
                        let c = at(point(p.x - px(15.), p.y + h / 2.));
                        tasks.push((to_el(Bounds::new(point(c.x - px(11.), c.y - px(11.)), size(px(22.), px(22.)))), *mark));
                    }
                }
                Deco::Image { at: a, end, src } => {
                    let Some((top, _)) = line_top(*a) else { continue };
                    let shown_top = e.layout.iter().find(|l| l.src.start == *a).map_or(px(0.), |l| if l.blank { px(0.) } else { l.row_h });
                    let (w, h) = e.images.get(src).and_then(|i| i.as_ref()).map_or((f32::from(column_w).min(320.), 44.), |(_, s)| live::fit(*s, f32::from(column_w)));
                    let r = Bounds::new(at(point(px(0.), top + shown_top + px(8.))), size(px(w), px(h)));
                    if e.images.get(src).is_none_or(|i| i.is_none()) {
                        let s = format!("{}  ·  {src}", e.image_missing);
                        let run = TextRun { len: s.len(), font: gpui::font(crate::ui::ui_font()), color: colors.muted, background_color: None, underline: None, strikethrough: None };
                        missing.push((r, window.text_system().shape_line(s.into(), px(12.), &[run], None)));
                    }
                    pictures.push((to_el(r), src.clone(), *end));
                }
                Deco::Table { index, rows } => {
                    let cols = rows.iter().map(|(_, c)| c.len()).max().unwrap_or(0).max(1);
                    let shaped: Vec<Vec<gpui::ShapedLine>> = rows
                        .iter()
                        .enumerate()
                        .map(|(k, (_, cells))| {
                            cells
                                .iter()
                                .map(|(_, s)| {
                                    let base = live::Style { bold: k == 0, ..live::Style { size: 14.0, bold: false, italic: false, mono: false, tint: Tint::Text, underline: false, strike: false, bg: Bg::None, hidden: false } };
                                    let (pieces, _) = live::rich(s, base);
                                    let (shown, runs, _) = shown_text(s, &pieces, &colors);
                                    window.text_system().shape_line(shown.into(), px(14.), &runs, None)
                                })
                                .collect()
                        })
                        .collect();
                    let mut widths = vec![px(70.); cols];
                    for row in &shaped {
                        for (j, s) in row.iter().enumerate() {
                            widths[j] = widths[j].max((s.width + px(24.)).min(column_w * 0.6));
                        }
                    }
                    let total: Pixels = widths.iter().copied().fold(px(0.), |a, b| a + b);
                    if total > column_w {
                        let k = column_w / total;
                        widths.iter_mut().for_each(|w| *w = *w * k);
                    }
                    for (k, (start, _)) in rows.iter().enumerate() {
                        let Some((top, h)) = line_top(*start) else { continue };
                        let mut x = px(0.);
                        for (j, w) in widths.iter().enumerate() {
                            let cell = Bounds::new(at(point(x, top)), size(*w, h));
                            cells.push(((*index, k, j), to_el(cell), cols));
                            if let Some(s) = shaped.get(k).and_then(|r| r.get(j)) {
                                cell_texts.push((Bounds::new(point(cell.origin.x + px(8.), cell.origin.y + (h - px(20.)) / 2.), size(*w - px(16.), px(20.))), s.clone()));
                            }
                            x += *w;
                        }
                    }
                }
                _ => {}
            }
        }
        for (range, url) in &e.live.links {
            let (Some(a), Some(b)) = (e.position(range.start), e.position(range.end)) else { continue };
            let h = e.row_h(range.start);
            if md::is_file(url) && a.y == b.y {
                chips.push((to_el(Bounds::from_corners(at(point(a.x - px(21.), a.y + px(2.))), at(point(b.x + px(7.), a.y + h - px(2.))))), url.clone()));
            } else if a.y == b.y {
                links.push((to_el(Bounds::from_corners(at(a), at(point(b.x, a.y + h)))), url.clone()));
            }
        }
        self.editor.update(cx, |e, _| {
            e.cells = cells;
            e.tasks = tasks;
            e.links = links;
            e.pictures = pictures;
            e.chips = chips;
        });
        Prepaint { cursor, selection, header, placeholder, cell_texts, missing }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), prepaint: &mut Prepaint, window: &mut Window, cx: &mut App) {
        let c = self.colors;
        let (focus, focused_cell) = {
            let e = self.editor.read(cx);
            (e.focus.clone(), e.cell.as_ref().map(|c| (c.table, c.row, c.col)))
        };
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.editor.clone()), cx);
        let e = self.editor.read(cx);
        let scroll = e.scroll;
        let origin = point(bounds.origin.x + e.column_x, bounds.origin.y + e.text_top - scroll);
        let column_w = e.column_w;
        let from_el = |b: Bounds<Pixels>| Bounds::new(point(b.origin.x + bounds.origin.x, b.origin.y + bounds.origin.y - scroll), b.size);
        let at = |p: Point<Pixels>| point(origin.x + p.x, origin.y + p.y);
        let line_of = |i: usize| e.layout.iter().find(|l| l.src.start <= i && i <= l.src.end);
        let images: Vec<(Bounds<Pixels>, Option<Arc<RenderImage>>)> = e.pictures.iter().map(|(b, src, _)| (from_el(*b), e.images.get(src).and_then(|i| i.as_ref()).map(|(r, _)| r.clone()))).collect();
        let cells = e.cells.clone();
        let chips = e.chips.clone();
        let tasks: Vec<(Bounds<Pixels>, bool)> = e.tasks.iter().map(|(b, mark)| (*b, e.text.as_bytes().get(*mark).is_some_and(|m| *m != b' '))).collect();
        let decos = e.live.decos.clone();
        let mut lines: Vec<(Point<Pixels>, Pixels, WrappedLine, bool, Pixels)> = Vec::new();
        let mut quads: Vec<(Bounds<Pixels>, Hsla, Pixels)> = Vec::new();
        let mut bullets: Vec<(Point<Pixels>, bool)> = Vec::new();
        let mut rules: Vec<Pixels> = Vec::new();
        for l in &e.layout {
            let y = origin.y + l.top;
            if y + l.height < bounds.top() || y > bounds.bottom() {
                continue;
            }
            lines.push((point(origin.x + l.lead, y), l.row_h, l.line.clone(), l.blank, l.height));
        }
        for d in &decos {
            match d {
                Deco::Bullet { at: a, level } => {
                    if let Some(p) = e.position(*a) {
                        let h = e.row_h(*a);
                        bullets.push((at(point(p.x - px(11.), p.y + h / 2.)), level % 2 == 0));
                    }
                }
                Deco::Quote { from, to } => {
                    if let (Some(a), Some(b)) = (line_of(*from), line_of(*to)) {
                        quads.push((Bounds::from_corners(at(point(px(2.), a.top + px(3.))), at(point(px(5.), b.top + b.height - px(3.)))), Hsla { a: c.accent.a * 0.6, ..c.accent }, px(1.5)));
                    }
                }
                Deco::Rule { at: a } => {
                    if let Some(l) = line_of(*a) {
                        rules.push(origin.y + l.top + l.height / 2.);
                    }
                }
                _ => {}
            }
        }
        let code_blocks: Vec<Bounds<Pixels>> = decos
            .iter()
            .filter_map(|d| if let Deco::Code { from, to } = d { Some((*from, *to)) } else { None })
            .filter_map(|(f, t)| Some(Bounds::from_corners(at(point(px(0.), line_of(f)?.top)), at(point(column_w, { let l = line_of(t)?; l.top + l.height })))))
            .collect();
        // Each table: its outline, its header's band, its lines.
        let mut tables: Vec<(Bounds<Pixels>, Pixels, Vec<Pixels>, Vec<Pixels>)> = Vec::new();
        {
            let mut by: HashMap<usize, Vec<(usize, usize, Bounds<Pixels>)>> = HashMap::new();
            for ((t, r, col), b, _) in &cells {
                by.entry(*t).or_default().push((*r, *col, from_el(*b)));
            }
            let mut keys: Vec<usize> = by.keys().copied().collect();
            keys.sort();
            for t in keys {
                let v = &by[&t];
                let left = v.iter().map(|x| x.2.left()).fold(px(f32::MAX), |a, b| a.min(b));
                let right = v.iter().map(|x| x.2.right()).fold(px(f32::MIN), |a, b| a.max(b));
                let top = v.iter().map(|x| x.2.top()).fold(px(f32::MAX), |a, b| a.min(b));
                let bottom = v.iter().map(|x| x.2.bottom()).fold(px(f32::MIN), |a, b| a.max(b));
                let head = v.iter().filter(|x| x.0 == 0).map(|x| x.2.bottom()).fold(top, |a, b| a.max(b));
                let mut rows: Vec<Pixels> = v.iter().filter(|x| x.0 > 0 && x.1 == 0).map(|x| x.2.top()).collect();
                rows.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let cols: Vec<Pixels> = v.iter().filter(|x| x.0 == 0 && x.1 > 0).map(|x| x.2.left()).collect();
                tables.push((Bounds::from_corners(point(left, top), point(right, bottom)), head, rows, cols));
            }
        }
        let editing_rect = focused_cell.and_then(|k| cells.iter().find(|(key, ..)| *key == k).map(|(_, b, _)| from_el(*b)));
        let over_link = e.over_link;
        let _ = over_link;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(h) = &prepaint.header {
                let x = bounds.origin.x + (bounds.size.width - h.width()) / 2.;
                let _ = h.paint(point(x, bounds.origin.y + px(14.) - scroll), px(16.), TextAlign::Left, None, window, cx);
            }
            for b in &code_blocks {
                window.paint_quad(fill(*b, c.block).corner_radii(px(8.)));
                window.paint_quad(gpui::outline(*b, c.line, gpui::BorderStyle::Solid).corner_radii(px(8.)));
            }
            for (outer, head, ..) in &tables {
                let band = Bounds::from_corners(outer.origin, point(outer.right(), *head));
                window.paint_quad(fill(band, c.block).corner_radii(Corners { top_left: px(6.), top_right: px(6.), bottom_left: px(0.), bottom_right: px(0.) }));
            }
            for (b, _) in &chips {
                let b = from_el(*b);
                window.paint_quad(fill(b, c.hover).corner_radii(px(6.)));
                let _ = window.paint_svg(Bounds::new(point(b.origin.x + px(4.), b.origin.y + (b.size.height - px(13.)) / 2.), size(px(13.), px(13.))), "icons/paperclip.svg".into(), gpui::TransformationMatrix::unit(), c.accent, cx);
            }
            for b in &prepaint.selection {
                window.paint_quad(fill(*b, Hsla { a: 0.3, ..c.accent }));
            }
            if let Some(p) = &prepaint.placeholder {
                let _ = p.paint(origin, px(22.5), TextAlign::Left, None, window, cx);
            }
            for (p, row_h, line, blank, _) in &lines {
                if *blank {
                    continue;
                }
                let _ = line.paint_background(*p, *row_h, TextAlign::Left, None, window, cx);
                let _ = line.paint(*p, *row_h, TextAlign::Left, None, window, cx);
            }
            for (p, filled) in &bullets {
                let r = if *filled { px(2.8) } else { px(2.6) };
                let b = Bounds::new(point(p.x - r, p.y - r), size(r * 2., r * 2.));
                if *filled {
                    window.paint_quad(fill(b, c.accent).corner_radii(r));
                } else {
                    window.paint_quad(gpui::outline(b, c.accent, gpui::BorderStyle::Solid).corner_radii(r));
                }
            }
            for (b, done) in &tasks {
                let b = from_el(*b);
                let center = b.center();
                if *done {
                    let r = px(8.5);
                    window.paint_quad(fill(Bounds::new(point(center.x - r, center.y - r), size(r * 2., r * 2.)), c.accent).corner_radii(r));
                    let mut path = PathBuilder::stroke(px(1.8));
                    path.move_to(point(center.x - px(3.8), center.y + px(0.2)));
                    path.line_to(point(center.x - px(1.0), center.y + px(3.0)));
                    path.line_to(point(center.x + px(4.0), center.y - px(3.0)));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, c.on_accent);
                    }
                } else {
                    let r = px(8.);
                    let ring = Bounds::new(point(center.x - r, center.y - r), size(r * 2., r * 2.));
                    window.paint_quad(gpui::quad(ring, r, gpui::transparent_black(), px(1.4), c.muted, gpui::BorderStyle::Solid));
                }
            }
            for (b, color, r) in &quads {
                window.paint_quad(fill(*b, *color).corner_radii(*r));
            }
            for y in &rules {
                window.paint_quad(fill(Bounds::new(point(origin.x, *y), size(column_w, px(1.))), c.line));
            }
            for (outer, _, rows, cols) in &tables {
                for y in rows {
                    window.paint_quad(fill(Bounds::new(point(outer.left(), *y), size(outer.size.width, px(1.))), c.line));
                }
                for x in cols {
                    window.paint_quad(fill(Bounds::new(point(*x, outer.top()), size(px(1.), outer.size.height)), c.line));
                }
                window.paint_quad(gpui::outline(*outer, c.line, gpui::BorderStyle::Solid).corner_radii(px(6.)));
            }
            for (b, s) in &prepaint.cell_texts {
                if editing_rect.is_some_and(|r| r.contains(&b.origin)) {
                    continue;
                }
                window.with_content_mask(Some(ContentMask { bounds: *b }), |window| {
                    let _ = s.paint(b.origin, px(20.), window, cx);
                });
            }
            if let Some(r) = editing_rect {
                window.paint_quad(fill(r, Hsla { a: 0.08, ..c.accent }).corner_radii(px(4.)));
                window.paint_quad(gpui::quad(r, px(4.), gpui::transparent_black(), px(1.5), c.accent, gpui::BorderStyle::Solid));
            }
            for (b, img) in &images {
                match img {
                    Some(img) => {
                        let _ = window.paint_image(*b, Corners::all(px(8.)), img.clone(), 0, false);
                    }
                    None => window.paint_quad(fill(*b, c.block).corner_radii(px(8.))),
                }
            }
            for (b, s) in &prepaint.missing {
                let _ = s.paint(point(b.center().x - s.width / 2., b.center().y - px(9.)), px(18.), window, cx);
            }
            if focus.is_focused(window)
                && let Some(cur) = prepaint.cursor
            {
                window.paint_quad(fill(cur, c.accent));
            }
        });
    }
}

impl Render for NoteEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = cx.global::<super::Look>();
        let g = &look.glass;
        let colors = Colors {
            text: g.text,
            muted: g.muted,
            accent: g.accent,
            code: super::colors::hsla(look.theme.ansi[3]),
            hover: g.hover,
            block: Hsla { a: (g.hover.a * 1.4).min(1.0), ..g.hover },
            line: Hsla { a: (g.edge.a * 1.6).min(1.0), ..g.edge },
            on_accent: g.on_accent,
        };
        // The cell being edited, its field over it.
        let cell = self.cell.as_ref().and_then(|c| {
            let (_, b, _) = self.cells.iter().find(|(k, ..)| *k == (c.table, c.row, c.col))?;
            Some(
                div()
                    .absolute()
                    .left(b.origin.x + px(8.))
                    .top(b.origin.y - self.scroll + (b.size.height - px(20.)) / 2.)
                    .w(b.size.width - px(16.))
                    .h(px(20.))
                    .text_size(px(14.))
                    .when(c.row == 0, |d| d.font_weight(FontWeight::BOLD))
                    .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                        let k = &ev.keystroke;
                        let moved = match k.key.as_str() {
                            "tab" if k.modifiers.shift => Some(CellMove::Prev),
                            "tab" => Some(CellMove::Next),
                            _ => None,
                        };
                        if let Some(m) = moved {
                            this.move_cell(m, window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(c.field.clone()),
            )
        });
        div()
            .relative()
            .when(self.compact, |d| d.w_full().h(self.auto_h))
            .when(!self.compact, |d| d.size_full())
            .track_focus(&self.focus)
            .cursor(if self.over_link {
                CursorStyle::PointingHand
            } else if self.over_picture {
                CursorStyle::Arrow
            } else {
                CursorStyle::IBeam
            })
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll_wheel(cx.listener(Self::on_scroll))
            .child(NoteText { editor: cx.entity(), colors })
            .children(cell)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_marks_mapped() {
        // "- [ ] pain" rendered: "pain" shown from byte 6.
        let map = vec![(0, 6, 4)];
        assert_eq!(shown_of(&map, 0), 0);
        assert_eq!(shown_of(&map, 8), 2);
        assert_eq!(shown_of(&map, 10), 4);
        assert_eq!(source_of(&map, 0, 0..10), 6);
        assert_eq!(source_of(&map, 3, 0..10), 9);
        // "un **gras**": "un " then "gras", the marks hidden.
        let map = vec![(0, 0, 3), (3, 5, 4)];
        assert_eq!(shown_of(&map, 4), 3);
        assert_eq!(source_of(&map, 5, 0..11), 7);
    }
}
