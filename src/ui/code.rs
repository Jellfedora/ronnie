//! A code editor: the text of a file with its line numbers and syntax colors, typed (the input method
//! included), selected with the mouse or the keyboard, copied, pasted, undone; indentation helpers
//! (Tab, Shift+Tab, Enter, ⌘ /), nano's line keys (⌃ K, ⌃ U), lines moved (⌥ ↑ ↓) and duplicated
//! (⌥ ⇧ ↑ ↓), and the search's matches lit. Only the lines in sight are laid out, so big files stay
//! quick. What it knows of languages is in `crate::codetext`.

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle, Hitbox, HitboxBehavior, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta,
    ScrollWheelEvent, ShapedLine, SharedString, TextRun, UTF16Selection, Window, canvas, div, fill, point, prelude::*, px, size,
};

use crate::codetext::{Kind, Syntax};
use crate::ui::Look;
use crate::ui::pane::mono_font;

/// Above this size, no colors (the scanner would slow typing down).
const COLOR_MAX: usize = 2 * 1024 * 1024;
const FONT_SIZE: f32 = 13.;
const PAD_Y: f32 = 6.;
const PAD_X: f32 = 6.;

/// What the editor tells its owner.
pub enum CodeEvent {
    Changed,
    /// A right click, there: the menu of the text.
    Menu(Point<Pixels>),
}

/// What the menu of the text does.
#[derive(Clone, Copy)]
pub enum EditOp {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// One change, to undo it: `inserted` now at `at`, where `removed` was.
#[derive(Clone)]
struct Edit {
    at: usize,
    removed: String,
    inserted: String,
    before: (usize, usize),
    after: (usize, usize),
}

/// What was laid out last frame: where the text is, and the lines shown.
#[derive(Default)]
struct Layout {
    bounds: Option<Bounds<Pixels>>,
    /// Left of the text (past the line numbers).
    text_x: Pixels,
    line_h: Pixels,
    char_w: Pixels,
    /// The lines shown: their number (from 0), their layout (tabs as spaces).
    lines: Vec<(usize, ShapedLine)>,
    /// How many columns a row holds, when the lines wrap.
    cols: usize,
    /// The sideways scroll bar (lines wider than the editor): its track and thumb, and how far it goes.
    hbar: Option<(Bounds<Pixels>, Bounds<Pixels>, Pixels)>,
}

/// The lines cut into rows to fit the width (« Wrap lines »).
struct Wrapped {
    revision: u64,
    cols: usize,
    /// For each line, where its rows after the first start (bytes, in the text).
    breaks: Vec<Vec<usize>>,
    /// The first row of each line, and the number of rows at the end.
    firsts: Vec<usize>,
}

/// Where the rows of a line `raw` start after the first (bytes from its start), `cols` columns wide, tabs
/// every `tab`: after a space when one is in the row, else at the column.
fn wrap_line(raw: &str, cols: usize, tab: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let (mut col, mut row_start, mut row_col) = (0, 0, 0);
    let mut space: Option<(usize, usize)> = None;
    for (i, c) in raw.char_indices() {
        let w = if c == '\t' { tab - col % tab } else { 1 };
        if col + w - row_col > cols && i > row_start {
            let (at, at_col) = space.filter(|(s, _)| *s > row_start && *s <= i).unwrap_or((i, col));
            out.push(at);
            (row_start, row_col, space) = (at, at_col, None);
        }
        col += w;
        if c == ' ' || c == '\t' {
            space = Some((i + 1, col));
        }
    }
    out
}

pub struct CodeEditor {
    pub focus: FocusHandle,
    text: String,
    /// Where each line starts.
    starts: Vec<usize>,
    pub lang: &'static Syntax,
    pub indent: String,
    /// The selection: from `anchor` to `head` (the cursor).
    anchor: usize,
    head: usize,
    /// Up and down keep to this x.
    goal_x: Option<Pixels>,
    marked: Option<Range<usize>>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    last_edit: Option<Instant>,
    /// Bumped at each change.
    pub revision: u64,
    spans: Option<(u64, Vec<(Range<usize>, Kind)>)>,
    scroll: Point<Pixels>,
    layout: Layout,
    /// The search's matches (byte ranges), and the one picked.
    matches: Vec<Range<usize>>,
    current: Option<usize>,
    selecting: bool,
    /// Lines cut with ⌃ K, and the revision they were cut at (cut again right away: added to them).
    cut: (String, u64),
    /// The cursor brought into view at the next frame (centered when far).
    reveal: Option<bool>,
    /// Long lines wrap (not above `COLOR_MAX`).
    wrap: bool,
    wrapped: Option<Wrapped>,
    /// The widest line's columns (tabs as spaces), at a revision.
    widest: Option<(u64, usize)>,
    /// The sideways scroll bar's thumb held: where in it.
    hbar_grab: Option<Pixels>,
    /// The pointer over the sideways scroll bar.
    over_hbar: bool,
    /// Without line numbers (a SQL field).
    pub plain: bool,
    /// Shown, dimmed, while there is no text.
    pub placeholder: Option<SharedString>,
    /// Where the cursor was drawn last (in the window), for a list of suggestions under it.
    pub caret: Option<Bounds<Pixels>>,
}

impl EventEmitter<CodeEvent> for CodeEditor {}

impl CodeEditor {
    pub fn new(text: String, lang: &'static Syntax, indent: String, cx: &mut Context<Self>) -> Self {
        let mut e = Self {
            focus: cx.focus_handle(),
            text,
            starts: Vec::new(),
            lang,
            indent,
            anchor: 0,
            head: 0,
            goal_x: None,
            marked: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            revision: 0,
            spans: None,
            scroll: point(px(0.), px(0.)),
            layout: Layout::default(),
            matches: Vec::new(),
            current: None,
            selecting: false,
            cut: (String::new(), u64::MAX),
            reveal: None,
            wrap: false,
            wrapped: None,
            widest: None,
            hbar_grab: None,
            over_hbar: false,
            plain: false,
            placeholder: None,
            caret: None,
        };
        e.index();
        e
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn wraps(&self) -> bool {
        self.wrap
    }

    pub fn set_wrap(&mut self, on: bool, cx: &mut Context<Self>) {
        self.wrap = on;
        self.wrapped = None;
        self.scroll.x = px(0.);
        self.reveal = Some(true);
        cx.notify();
    }

    /// The widest line's columns, tabs as spaces.
    fn widest_cols(&mut self) -> usize {
        if let Some((rev, cols)) = self.widest
            && rev == self.revision
        {
            return cols;
        }
        let tab = if self.indent == "\t" { 4 } else { self.indent.len().max(1) };
        let cols = self.text.split('\n').map(|l| l.chars().map(|c| if c == '\t' { tab } else { 1 }).sum::<usize>()).max().unwrap_or(0);
        self.widest = Some((self.revision, cols));
        cols
    }

    /// The sideways scroll set from the pointer at `x` on the scroll bar (the thumb held at `grab`).
    fn hbar_to(&mut self, x: Pixels, grab: Pixels) {
        let Some((track, thumb, max)) = self.layout.hbar else { return };
        let room = (track.size.width - thumb.size.width).max(px(1.));
        let at = ((x - grab - track.left()) / room).clamp(0., 1.);
        self.scroll.x = max * at;
    }

    /// The rows brought up to date with the text and the width.
    fn ensure_wrap(&mut self) {
        let cols = self.layout.cols;
        if !self.wrap || cols == 0 || self.text.len() > COLOR_MAX {
            self.wrapped = None;
            return;
        }
        if self.wrapped.as_ref().is_some_and(|w| w.revision == self.revision && w.cols == cols) {
            return;
        }
        let tab = if self.indent == "\t" { 4 } else { self.indent.len().max(1) };
        let mut breaks = Vec::with_capacity(self.line_count());
        let mut firsts = Vec::with_capacity(self.line_count() + 1);
        let mut row = 0;
        for line in 0..self.line_count() {
            let start = self.line_start(line);
            let raw = &self.text[start..self.line_end(line)];
            let b: Vec<usize> = if raw.len() > cols { wrap_line(raw, cols, tab).into_iter().map(|i| start + i).collect() } else { Vec::new() };
            firsts.push(row);
            row += 1 + b.len();
            breaks.push(b);
        }
        firsts.push(row);
        self.wrapped = Some(Wrapped { revision: self.revision, cols, breaks, firsts });
    }

    /// Where the rows of `line` start.
    fn rows_of(&self, line: usize) -> Vec<usize> {
        let mut v = vec![self.line_start(line)];
        if let Some(b) = self.wrapped.as_ref().and_then(|w| w.breaks.get(line)) {
            v.extend_from_slice(b);
        }
        v
    }

    fn first_row(&self, line: usize) -> usize {
        self.wrapped.as_ref().and_then(|w| w.firsts.get(line).copied()).unwrap_or(line)
    }

    fn row_total(&self) -> usize {
        self.wrapped.as_ref().and_then(|w| w.firsts.last().copied()).unwrap_or(self.line_count()).max(1)
    }

    /// The line of a row, and which of its rows it is.
    fn row_line(&self, row: usize) -> (usize, usize) {
        match &self.wrapped {
            Some(w) => {
                let line = w.firsts.partition_point(|&f| f <= row).saturating_sub(1).min(self.line_count() - 1);
                (line, row - w.firsts[line])
            }
            None => (row.min(self.line_count() - 1), 0),
        }
    }

    /// The line of byte `offset`, and the row of it it is on.
    fn row_of(&self, offset: usize) -> (usize, usize) {
        let line = self.line_of(offset);
        let k = self.wrapped.as_ref().and_then(|w| w.breaks.get(line)).map_or(0, |b| b.partition_point(|&s| s <= offset));
        (line, k)
    }

    /// `at` kept on row `k` of `line` (past its end: before its last character, the next row starting there).
    fn in_row(&self, rows: &[usize], k: usize, at: usize) -> usize {
        let at = at.max(rows[k]);
        match rows.get(k + 1) {
            Some(&next) if at >= next => self.text[..next].char_indices().next_back().map_or(next, |(i, _)| i).max(rows[k]),
            _ => at,
        }
    }

    /// The text replaced (a reload): the cursor kept at its line, the history dropped.
    pub fn set_text(&mut self, text: String, cx: &mut Context<Self>) {
        let line = self.line_of(self.head);
        self.text = text;
        self.index();
        self.undo.clear();
        self.redo.clear();
        let at = self.line_start(line.min(self.starts.len() - 1));
        (self.anchor, self.head) = (at, at);
        self.revision += 1;
        cx.notify();
    }

    fn index(&mut self) {
        self.starts.clear();
        self.starts.push(0);
        self.starts.extend(self.text.match_indices('\n').map(|(i, _)| i + 1));
    }

    pub fn line_count(&self) -> usize {
        self.starts.len()
    }

    fn line_of(&self, offset: usize) -> usize {
        self.starts.partition_point(|&s| s <= offset).saturating_sub(1)
    }

    fn line_start(&self, line: usize) -> usize {
        self.starts.get(line).copied().unwrap_or(self.text.len())
    }

    /// The end of `line`, before its "\n".
    fn line_end(&self, line: usize) -> usize {
        self.starts.get(line + 1).map_or(self.text.len(), |s| s - 1)
    }

    /// Line and column (from 1, in characters) of the cursor.
    pub fn position(&self) -> (usize, usize) {
        let line = self.line_of(self.head);
        (line + 1, self.text[self.line_start(line)..self.head].chars().count() + 1)
    }

    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn selected_text(&self) -> &str {
        &self.text[self.selection()]
    }

    /// Selects `range` (bytes) and shows it.
    pub fn select(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        let fix = |i: usize| {
            let mut i = i.min(self.text.len());
            while !self.text.is_char_boundary(i) {
                i -= 1;
            }
            i
        };
        (self.anchor, self.head) = (fix(range.start), fix(range.end));
        self.goal_x = None;
        self.reveal = Some(true);
        cx.notify();
    }

    /// The cursor at the start of `line` (from 1), shown in the middle.
    pub fn go_to_line(&mut self, line: usize, cx: &mut Context<Self>) {
        let at = self.line_start(line.clamp(1, self.line_count()) - 1);
        self.select(at..at, cx);
    }

    /// The search's matches to light, and the one picked.
    pub fn set_matches(&mut self, matches: Vec<Range<usize>>, current: Option<usize>, cx: &mut Context<Self>) {
        self.matches = matches;
        self.current = current;
        cx.notify();
    }

    fn spans(&mut self) -> &[(Range<usize>, Kind)] {
        if self.text.len() > COLOR_MAX {
            return &[];
        }
        if self.spans.as_ref().is_none_or(|(r, _)| *r != self.revision) {
            self.spans = Some((self.revision, crate::codetext::spans(&self.text, self.lang)));
        }
        &self.spans.as_ref().expect("spans").1
    }

    // Editing.

    /// What the menu of the text asked.
    pub fn edit_op(&mut self, op: EditOp, cx: &mut Context<Self>) {
        let r = self.selection();
        match op {
            EditOp::Cut | EditOp::Copy => {
                if !r.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.text[r.clone()].to_owned()));
                    if matches!(op, EditOp::Cut) {
                        self.replace(r, "", None, cx);
                    }
                }
            }
            EditOp::Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.replace(r, &text.replace("\r\n", "\n"), None, cx);
                }
            }
            EditOp::SelectAll => {
                (self.anchor, self.head) = (0, self.text.len());
                cx.notify();
            }
        }
    }

    /// Replaces `range` with `text` (a replacement of the search), one step to undo.
    pub fn replace_range(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        if range.end <= self.text.len() {
            self.replace(range, text, None, cx);
        }
    }

    /// Every range of `matches` (in order, not overlapping) replaced with `text`, one step to undo.
    pub fn replace_all(&mut self, matches: &[Range<usize>], text: &str, cx: &mut Context<Self>) {
        let Some(first) = matches.first().map(|r| r.start) else { return };
        let last = matches.last().map_or(first, |r| r.end).min(self.text.len());
        let mut out = String::with_capacity(last - first);
        let mut at = first;
        for r in matches {
            out.push_str(&self.text[at..r.start]);
            out.push_str(text);
            at = r.end;
        }
        out.push_str(&self.text[at..last]);
        self.replace(first..last, &out, Some((first, first)), cx);
    }

    /// Replaces `range` with `text`, the selection then `after` (default: after the text).
    fn replace(&mut self, range: Range<usize>, text: &str, after: Option<(usize, usize)>, cx: &mut Context<Self>) {
        let before = (self.anchor, self.head);
        let removed = self.text[range.clone()].to_owned();
        self.text.replace_range(range.clone(), text);
        self.index();
        let end = range.start + text.len();
        (self.anchor, self.head) = after.unwrap_or((end, end));
        // Typing goes into one step while it keeps on.
        let typing = text.chars().count() == 1 && removed.is_empty() && !text.contains('\n');
        let merged = typing
            && self.last_edit.is_some_and(|t| t.elapsed() < Duration::from_secs(1))
            && self.undo.last_mut().is_some_and(|last| {
                if last.removed.is_empty() && last.at + last.inserted.len() == range.start {
                    last.inserted.push_str(text);
                    last.after = (self.anchor, self.head);
                    true
                } else {
                    false
                }
            });
        if !merged {
            self.undo.push(Edit { at: range.start, removed, inserted: text.to_owned(), before, after: (self.anchor, self.head) });
            if self.undo.len() > 1000 {
                self.undo.remove(0);
            }
        }
        self.last_edit = typing.then(Instant::now);
        self.redo.clear();
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.revision += 1;
        self.marked = None;
        self.goal_x = None;
        self.reveal = Some(false);
        cx.emit(CodeEvent::Changed);
        cx.notify();
    }

    fn undo_step(&mut self, redo: bool, cx: &mut Context<Self>) {
        let Some(edit) = (if redo { self.redo.pop() } else { self.undo.pop() }) else { return };
        if redo {
            self.text.replace_range(edit.at..edit.at + edit.removed.len(), &edit.inserted);
            (self.anchor, self.head) = edit.after;
            self.undo.push(edit);
        } else {
            self.text.replace_range(edit.at..edit.at + edit.inserted.len(), &edit.removed);
            (self.anchor, self.head) = edit.before;
            self.redo.push(edit);
        }
        self.index();
        self.last_edit = None;
        self.changed(cx);
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.text[..offset].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.text[offset..].chars().next().map_or(offset, |c| offset + c.len_utf8())
    }

    fn previous_word(&self, offset: usize) -> usize {
        let before = &self.text[..offset];
        let trimmed = before.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_');
        trimmed.rfind(|c: char| !c.is_alphanumeric() && c != '_').map_or(0, |i| i + trimmed[i..].chars().next().map_or(1, char::len_utf8))
    }

    fn next_word(&self, offset: usize) -> usize {
        let after = &self.text[offset..];
        let skip = after.len() - after.trim_start_matches(|c: char| !c.is_alphanumeric() && c != '_').len();
        let rest = &after[skip..];
        offset + skip + rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len())
    }

    fn move_to(&mut self, offset: usize, select: bool, cx: &mut Context<Self>) {
        self.head = offset;
        if !select {
            self.anchor = offset;
        }
        self.reveal = Some(false);
        cx.notify();
    }

    /// The lines the selection is on: from the start of the first to the end of the last (not the
    /// line it ends at the start of).
    fn selected_lines(&self) -> (usize, usize) {
        let r = self.selection();
        let first = self.line_of(r.start);
        let mut last = self.line_of(r.end);
        if last > first && r.end == self.line_start(last) {
            last -= 1;
        }
        (first, last)
    }

    /// Enter: the line's indentation kept, one level more after an opening bracket or a colon.
    fn newline(&mut self, cx: &mut Context<Self>) {
        let r = self.selection();
        let start = self.line_start(self.line_of(r.start));
        let line = &self.text[start..r.start];
        let mut indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        if line.trim_end().ends_with(['{', '[', '(', ':']) {
            indent.push_str(&self.indent);
        }
        self.replace(r, &format!("\n{indent}"), None, cx);
    }

    /// Tab: up to the next indentation stop; with a selection, its lines indented (or not, Shift).
    fn tab(&mut self, back: bool, cx: &mut Context<Self>) {
        let r = self.selection();
        if r.is_empty() && !back {
            let col = self.text[self.line_start(self.line_of(r.start))..r.start].chars().count();
            let insert = if self.indent == "\t" { "\t".to_owned() } else { " ".repeat(self.indent.len() - col % self.indent.len()) };
            self.replace(r, &insert, None, cx);
            return;
        }
        let indent = self.indent.clone();
        self.map_lines(cx, |lines| {
            lines
                .iter()
                .map(|l| {
                    if back {
                        let n = if l.starts_with('\t') { 1 } else { l.chars().take(indent.len().max(1)).take_while(|c| *c == ' ').count() };
                        l[n..].to_string()
                    } else if l.is_empty() {
                        String::new()
                    } else {
                        format!("{indent}{l}")
                    }
                })
                .collect()
        });
    }

    /// ⌘ /: the lines commented (or not, when they all are).
    fn comment(&mut self, cx: &mut Context<Self>) {
        let Some(mark) = self.lang.line_comment else { return };
        let prefix = format!("{mark} ");
        self.map_lines(cx, |lines| {
            let all = lines.iter().filter(|l| !l.trim().is_empty()).all(|l| l.trim_start().starts_with(mark));
            let min_indent = lines.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
            lines
                .iter()
                .map(|l| {
                    if l.trim().is_empty() {
                        l.to_string()
                    } else if all {
                        let lead = l.len() - l.trim_start().len();
                        let rest = &l[lead..];
                        let rest = rest.strip_prefix(prefix.as_str()).or_else(|| rest.strip_prefix(mark)).unwrap_or(rest);
                        format!("{}{rest}", &l[..lead])
                    } else {
                        format!("{}{prefix}{}", &l[..min_indent], &l[min_indent..])
                    }
                })
                .collect()
        });
    }

    /// The selected lines changed by `f`, then selected whole.
    fn map_lines(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&[&str]) -> Vec<String>) {
        let (first, last) = self.selected_lines();
        let (start, end) = (self.line_start(first), self.line_end(last));
        let block = self.text[start..end].to_owned();
        let lines: Vec<&str> = block.split('\n').collect();
        let joined = f(&lines).join("\n");
        let after = (start, start + joined.len());
        self.replace(start..end, &joined, Some(after), cx);
    }

    /// ⌃ K: the lines cut (nano's), into the clipboard; again right away, added to them.
    fn cut_lines(&mut self, cx: &mut Context<Self>) {
        let (first, last) = self.selected_lines();
        let (start, end) = (self.line_start(first), self.line_end(last));
        let mut lines = self.text[start..end].to_owned();
        lines.push('\n');
        if self.cut.1 == self.revision {
            self.cut.0.push_str(&lines);
        } else {
            self.cut.0 = lines;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(self.cut.0.clone()));
        // With the line break after them (or before, for the last line).
        let (from, to) = if end < self.text.len() { (start, end + 1) } else { (start.saturating_sub(1), end) };
        let at = from.min(self.text.len() - (to - from));
        self.replace(from..to, "", Some((at, at)), cx);
        self.cut.1 = self.revision;
    }

    /// ⌃ U: the lines cut put back, at the start of the line.
    fn paste_lines(&mut self, cx: &mut Context<Self>) {
        if self.cut.0.is_empty() {
            return;
        }
        let start = self.line_start(self.line_of(self.head));
        let insert = self.cut.0.clone();
        self.replace(start..start, &insert, None, cx);
    }

    /// ⌥ ⇧ ↑ ↓: the lines duplicated (down: the selection follows the copy).
    fn duplicate_lines(&mut self, down: bool, cx: &mut Context<Self>) {
        let (first, last) = self.selected_lines();
        let (start, end) = (self.line_start(first), self.line_end(last));
        let block = self.text[start..end].to_owned();
        let shift = if down { block.len() + 1 } else { 0 };
        let after = (self.anchor + shift, self.head + shift);
        self.replace(end..end, &format!("\n{block}"), Some(after), cx);
    }

    /// ⌥ ↑ ↓: the lines moved one up or down.
    fn move_lines(&mut self, up: bool, cx: &mut Context<Self>) {
        let (first, last) = self.selected_lines();
        let (start, end) = (self.line_start(first), self.line_end(last));
        let block = self.text[start..end].to_owned();
        if up {
            if first == 0 {
                return;
            }
            let prev = self.line_start(first - 1);
            let above = self.text[prev..start - 1].to_owned();
            let shift = above.len() + 1;
            let after = (self.anchor - shift, self.head - shift);
            self.replace(prev..end, &format!("{block}\n{above}"), Some(after), cx);
        } else {
            if last + 1 >= self.line_count() {
                return;
            }
            let next = self.line_end(last + 1);
            let below = self.text[end + 1..next].to_owned();
            let shift = below.len() + 1;
            let after = (self.anchor + shift, self.head + shift);
            self.replace(start..next, &format!("{below}\n{block}"), Some(after), cx);
        }
    }

    // Layout.

    /// The line as shown: tabs as spaces up to the next stop.
    fn shown(&self, line: usize) -> (String, Option<Vec<usize>>) {
        let raw = &self.text[self.line_start(line)..self.line_end(line)];
        if !raw.contains('\t') {
            return (raw.to_owned(), None);
        }
        let tab = if self.indent == "\t" { 4 } else { self.indent.len().max(1) };
        let mut out = String::with_capacity(raw.len() + 16);
        // For each byte of the line, where it is shown.
        let mut map = Vec::with_capacity(raw.len() + 1);
        let mut col = 0;
        for c in raw.chars() {
            for _ in 0..c.len_utf8() {
                map.push(out.len());
            }
            if c == '\t' {
                let n = tab - col % tab;
                out.extend(std::iter::repeat_n(' ', n));
                col += n;
            } else {
                out.push(c);
                col += 1;
            }
        }
        map.push(out.len());
        (out, Some(map))
    }

    fn shape(&mut self, line: usize, look: &Look, window: &Window) -> ShapedLine {
        let (shown, map) = self.shown(line);
        let start = self.line_start(line);
        let end = self.line_end(line);
        let to_shown = |i: usize| map.as_ref().map_or(i - start, |m| m[i - start]);
        let theme = &look.theme;
        let color = |k: Kind| {
            crate::ui::colors::hsla(match k {
                Kind::Text => theme.text,
                Kind::Comment => theme.text_muted,
                Kind::Str => theme.ansi[2],
                Kind::Number => theme.ansi[3],
                Kind::Keyword => theme.ansi[5],
                Kind::Key => theme.ansi[4],
                Kind::Tag => theme.ansi[6],
            })
        };
        let font = gpui::font(mono_font());
        let run = |len: usize, color: Hsla| TextRun { len, font: font.clone(), color, background_color: None, underline: None, strikethrough: None };
        let mut runs = Vec::new();
        let mut at = start;
        let spans = self.spans();
        let from = spans.partition_point(|(r, _)| r.end <= start);
        for (r, k) in &spans[from..] {
            if r.start >= end {
                break;
            }
            let (a, b) = (r.start.max(start), r.end.min(end));
            if a > at {
                runs.push(run(to_shown(a) - to_shown(at), color(Kind::Text)));
            }
            if b > a {
                runs.push(run(to_shown(b) - to_shown(a), color(*k)));
            }
            at = b;
        }
        if end > at {
            runs.push(run(to_shown(end) - to_shown(at), color(Kind::Text)));
        }
        runs.retain(|r| r.len > 0);
        window.text_system().shape_line(SharedString::from(shown), px(FONT_SIZE), &runs, None)
    }

    /// The x of byte `offset` (of `line`), in its layout.
    fn x_of(&self, line: usize, layout: &ShapedLine, offset: usize) -> Pixels {
        let (_, map) = self.shown(line);
        let i = offset - self.line_start(line);
        layout.x_for_index(map.as_ref().map_or(i, |m| m[i]))
    }

    /// The byte of `line` nearest to `x`.
    fn offset_at_x(&self, line: usize, layout: &ShapedLine, x: Pixels) -> usize {
        let shown = layout.closest_index_for_x(x);
        let (_, map) = self.shown(line);
        let i = match map {
            Some(m) => m.iter().rposition(|&s| s <= shown).unwrap_or(0),
            None => shown,
        };
        let mut at = self.line_start(line) + i.min(self.line_end(line) - self.line_start(line));
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    fn laid_out(&self, line: usize) -> Option<&ShapedLine> {
        self.layout.lines.iter().find(|(l, _)| *l == line).map(|(_, s)| s)
    }

    /// The byte under `p` (window coordinates).
    fn index_at(&mut self, p: Point<Pixels>, window: &Window, cx: &App) -> usize {
        let Some(b) = self.layout.bounds else { return 0 };
        self.ensure_wrap();
        let lh = self.layout.line_h.max(px(1.));
        let y = p.y - b.top() - px(PAD_Y) + self.scroll.y;
        let row = ((y / lh).floor().max(0.) as usize).min(self.row_total() - 1);
        let (line, k) = self.row_line(row);
        let x = p.x - b.left() - self.layout.text_x + self.scroll.x;
        let look = cx.global::<Look>().clone();
        let layout = match self.laid_out(line) {
            Some(l) => l.clone(),
            None => self.shape(line, &look, window),
        };
        let rows = self.rows_of(line);
        let base = self.x_of(line, &layout, rows[k]);
        let at = self.offset_at_x(line, &layout, x + base);
        self.in_row(&rows, k, at)
    }

    /// ↑ ↓ (and page): the same x, `rows` lines away.
    fn vertical(&mut self, rows: isize, window: &Window, cx: &App) -> usize {
        let look = cx.global::<Look>().clone();
        self.ensure_wrap();
        let (line, k) = self.row_of(self.head);
        let here = self.shape(line, &look, window);
        let starts = self.rows_of(line);
        let x = match self.goal_x {
            Some(x) => x,
            None => self.x_of(line, &here, self.head) - self.x_of(line, &here, starts[k]),
        };
        self.goal_x = Some(x);
        let target = (self.first_row(line) + k) as isize + rows;
        if target < 0 {
            return 0;
        }
        if target as usize >= self.row_total() {
            return self.text.len();
        }
        let (line, k) = self.row_line(target as usize);
        let layout = self.shape(line, &look, window);
        let starts = self.rows_of(line);
        let base = self.x_of(line, &layout, starts[k]);
        let at = self.offset_at_x(line, &layout, x + base);
        self.in_row(&starts, k, at)
    }

    fn page(&self) -> isize {
        let lh = f32::from(self.layout.line_h).max(1.);
        self.layout.bounds.map_or(20, |b| (f32::from(b.size.height) / lh) as isize - 2).max(1)
    }

    // Keys and the mouse.

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let mac = cfg!(target_os = "macos");
        let command = if mac { m.platform } else { m.control };
        let word = if mac { m.alt } else { m.control };
        let shift = m.shift;
        let handled = match k.key.as_str() {
            "enter" if !command => {
                self.newline(cx);
                true
            }
            "tab" if !command && !m.control => {
                self.tab(shift, cx);
                true
            }
            "/" if command => {
                self.comment(cx);
                true
            }
            "k" if m.control && !m.platform => {
                self.cut_lines(cx);
                true
            }
            "u" if m.control && !m.platform => {
                self.paste_lines(cx);
                true
            }
            "up" | "down" if m.alt && shift => {
                self.duplicate_lines(k.key == "down", cx);
                true
            }
            "up" | "down" if m.alt => {
                self.move_lines(k.key == "up", cx);
                true
            }
            "backspace" => {
                let r = self.selection();
                let r = if r.is_empty() {
                    let to = if command && mac { self.line_start(self.line_of(r.start)) } else if word { self.previous_word(r.start) } else { self.previous_boundary(r.start) };
                    to..r.start
                } else {
                    r
                };
                self.replace(r, "", None, cx);
                true
            }
            "delete" => {
                let r = self.selection();
                let r = if r.is_empty() {
                    let to = if word { self.next_word(r.start) } else { self.next_boundary(r.start) };
                    r.start..to
                } else {
                    r
                };
                self.replace(r, "", None, cx);
                true
            }
            "left" | "right" => {
                let left = k.key == "left";
                let r = self.selection();
                let line = self.line_of(self.head);
                let to = if command && mac {
                    if left {
                        // To the first non-blank of the line, then its very start.
                        let start = self.line_start(line);
                        let first = start + self.text[start..self.line_end(line)].len() - self.text[start..self.line_end(line)].trim_start().len();
                        if self.head == first { start } else { first }
                    } else {
                        self.line_end(line)
                    }
                } else if word {
                    if left { self.previous_word(self.head) } else { self.next_word(self.head) }
                } else if !shift && !r.is_empty() {
                    if left { r.start } else { r.end }
                } else if left {
                    self.previous_boundary(self.head)
                } else {
                    self.next_boundary(self.head)
                };
                self.goal_x = None;
                self.move_to(to, shift, cx);
                true
            }
            "up" | "down" => {
                let to = if command && mac {
                    if k.key == "up" { 0 } else { self.text.len() }
                } else {
                    self.vertical(if k.key == "up" { -1 } else { 1 }, window, cx)
                };
                let goal = self.goal_x;
                self.move_to(to, shift, cx);
                self.goal_x = if command { None } else { goal };
                true
            }
            "pageup" | "pagedown" => {
                let rows = if k.key == "pageup" { -self.page() } else { self.page() };
                let to = self.vertical(rows, window, cx);
                let goal = self.goal_x;
                self.move_to(to, shift, cx);
                self.goal_x = goal;
                true
            }
            "home" | "end" => {
                let to = if command {
                    if k.key == "home" { 0 } else { self.text.len() }
                } else {
                    let line = self.line_of(self.head);
                    if k.key == "home" { self.line_start(line) } else { self.line_end(line) }
                };
                self.goal_x = None;
                self.move_to(to, shift, cx);
                true
            }
            "a" if command => {
                (self.anchor, self.head) = (0, self.text.len());
                cx.notify();
                true
            }
            "c" | "x" if command => {
                let r = self.selection();
                if !r.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.text[r.clone()].to_owned()));
                    if k.key == "x" {
                        self.replace(r, "", None, cx);
                    }
                }
                true
            }
            "v" if command => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    let text = text.replace("\r\n", "\n");
                    self.replace(self.selection(), &text, None, cx);
                }
                true
            }
            "z" if command => {
                self.undo_step(shift, cx);
                true
            }
            "y" if command && !mac => {
                self.undo_step(true, cx);
                true
            }
            _ => false,
        };
        if handled {
            cx.stop_propagation();
        }
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        // The sideways scroll bar: its thumb taken, or brought under the pointer.
        if let Some((track, thumb, _)) = self.layout.hbar
            && track.contains(&ev.position)
        {
            let grab = if thumb.contains(&ev.position) { ev.position.x - thumb.left() } else { thumb.size.width / 2. };
            self.hbar_grab = Some(grab);
            self.hbar_to(ev.position.x, grab);
            cx.notify();
            return;
        }
        let at = self.index_at(ev.position, window, cx);
        self.goal_x = None;
        if ev.click_count >= 3 {
            let line = self.line_of(at);
            (self.anchor, self.head) = (self.line_start(line), self.starts.get(line + 1).copied().unwrap_or(self.text.len()));
        } else if ev.click_count == 2 {
            (self.anchor, self.head) = (self.previous_word(self.next_boundary(at).min(self.text.len())).min(at), self.next_word(at));
        } else {
            self.selecting = true;
            self.move_to(at, ev.modifiers.shift, cx);
        }
        cx.notify();
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(grab) = self.hbar_grab {
            if ev.pressed_button == Some(MouseButton::Left) {
                self.hbar_to(ev.position.x, grab);
                cx.notify();
            } else {
                self.hbar_grab = None;
                cx.notify();
            }
            return;
        }
        let over = !self.selecting && self.layout.hbar.is_some_and(|(track, ..)| track.contains(&ev.position));
        if over != self.over_hbar {
            self.over_hbar = over;
            cx.notify();
        }
        if self.selecting && ev.pressed_button == Some(MouseButton::Left) {
            let at = self.index_at(ev.position, window, cx);
            self.move_to(at, true, cx);
        }
    }

    fn on_scroll(&mut self, ev: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let lh = self.layout.line_h.max(px(1.));
        let mut d = match ev.delta {
            ScrollDelta::Pixels(p) => p,
            ScrollDelta::Lines(l) => point(lh * l.x * 3., lh * l.y * 3.),
        };
        // Shift and a wheel that only turns up and down: sideways.
        if ev.modifiers.shift && d.x == px(0.) {
            d = point(d.y, px(0.));
        }
        self.scroll.y = (self.scroll.y - d.y).max(px(0.));
        if self.wrapped.is_none() {
            self.scroll.x = (self.scroll.x - d.x).max(px(0.));
        }
        self.clamp_scroll();
        cx.notify();
    }

    fn clamp_scroll(&mut self) {
        let Some(b) = self.layout.bounds else { return };
        let lh = self.layout.line_h;
        let max = (lh * self.row_total() as f32 + px(PAD_Y * 2.) - b.size.height + lh * 3.).max(px(0.));
        self.scroll.y = self.scroll.y.min(max);
    }

    // UTF-16, for the input method.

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

    /// Lays out the lines in sight, the cursor kept in view.
    fn prepare(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) -> Frame {
        let look = cx.global::<Look>().clone();
        let g = look.glass.clone();
        let font_id = window.text_system().resolve_font(&gpui::font(mono_font()));
        let char_w = window.text_system().advance(font_id, px(FONT_SIZE), '0').map(|s| s.width).unwrap_or(px(FONT_SIZE * 0.6));
        let lh = px((FONT_SIZE * 1.5).round());
        let digits = self.line_count().to_string().len().max(3) as f32;
        let gutter = if self.plain { px(0.) } else { char_w * digits + px(22.) };
        self.layout.bounds = Some(bounds);
        self.layout.line_h = lh;
        self.layout.char_w = char_w;
        self.layout.text_x = gutter + px(PAD_X);
        let text_w = bounds.size.width - gutter - px(PAD_X * 2.);
        self.layout.cols = ((text_w / char_w).floor().max(8.)) as usize;
        self.ensure_wrap();
        let wrapping = self.wrapped.is_some();
        if wrapping {
            self.scroll.x = px(0.);
        }

        // The cursor in view.
        if let Some(center) = self.reveal.take() {
            let (line, k) = self.row_of(self.head);
            let top = lh * (self.first_row(line) + k) as f32;
            let h = bounds.size.height - px(PAD_Y * 2.);
            if top < self.scroll.y || top + lh > self.scroll.y + h {
                self.scroll.y = if center { (top - h / 2.).max(px(0.)) } else if top < self.scroll.y { top } else { top + lh - h };
            }
            let layout = self.shape(line, &look, window);
            let x = self.x_of(line, &layout, self.head);
            if wrapping {
            } else if x < self.scroll.x {
                self.scroll.x = (x - char_w * 4.).max(px(0.));
            } else if x > self.scroll.x + text_w - char_w * 2. {
                self.scroll.x = x - text_w + char_w * 8.;
            }
        }
        self.clamp_scroll();
        // Not past the widest line; a scroll bar under the text when it is wider than the editor.
        self.layout.hbar = None;
        if !wrapping {
            let content_w = char_w * (self.widest_cols() + 2) as f32;
            let max = (content_w - text_w).max(px(0.));
            self.scroll.x = self.scroll.x.min(max).max(px(0.));
            if max > px(0.) {
                let track = Bounds::new(point(bounds.left() + gutter + px(4.), bounds.bottom() - px(10.)), size((bounds.size.width - gutter - px(8.)).max(px(1.)), px(10.)));
                let thumb_w = (track.size.width * (text_w / content_w)).max(px(30.)).min(track.size.width);
                let thumb_x = track.left() + (track.size.width - thumb_w) * (self.scroll.x / max);
                self.layout.hbar = Some((track, Bounds::new(point(thumb_x, track.top() + px(2.)), size(thumb_w, px(6.))), max));
            }
        }

        let first = (self.scroll.y / lh).floor().max(0.) as usize;
        let rows = (bounds.size.height / lh).ceil() as usize + 1;
        let last = (first + rows).min(self.row_total());
        let origin_y = bounds.top() + px(PAD_Y) - self.scroll.y;
        let text_left = bounds.left() + gutter + px(PAD_X) - self.scroll.x;
        let focused = self.focus.is_focused(window);
        let sel = self.selection();
        let accent = g.accent;
        let mut frame = Frame { line_h: lh, ..Default::default() };
        self.layout.lines.clear();
        let theme_text = crate::ui::colors::hsla(look.theme.text);
        let muted = crate::ui::colors::hsla(look.theme.text_muted);
        let (cursor_line, cursor_k) = self.row_of(self.head);
        let mut row = first;
        while row < last {
            let (line, k0) = self.row_line(row);
            let layout = self.shape(line, &look, window);
            let le = self.line_end(line);
            let starts = self.rows_of(line);
            for k in k0..starts.len() {
                if row >= last {
                    break;
                }
                let y = origin_y + lh * row as f32;
                let last_row = k + 1 == starts.len();
                let (rs, re) = (starts[k], starts.get(k + 1).copied().unwrap_or(le));
                // The whole line drawn shifted so this row shows at the left, clipped to it.
                let base = self.x_of(line, &layout, rs);
                let left = text_left - base;
                let row_w = if last_row { bounds.size.width } else { self.x_of(line, &layout, re) - base };
                if line == cursor_line && sel.is_empty() {
                    frame.under.push((Bounds::new(point(bounds.left() + gutter, y), size(bounds.size.width - gutter, lh)), gpui::hsla(0., 0., 1., 0.04)));
                }
                // The search's matches.
                let from = self.matches.partition_point(|r| r.end <= rs);
                for (i, r) in self.matches[from..].iter().enumerate() {
                    if r.start > re || (r.start == re && !last_row) {
                        break;
                    }
                    let (a, b) = (r.start.max(rs), r.end.min(re));
                    let x0 = self.x_of(line, &layout, a);
                    let x1 = if r.end > le { layout.width + char_w } else { self.x_of(line, &layout, b) };
                    let strong = self.current == Some(from + i);
                    frame.under.push((Bounds::new(point(left + x0, y), size((x1 - x0).max(px(2.)), lh)), fade(accent, if strong { 0.5 } else { 0.22 })));
                }
                // The selection.
                if !sel.is_empty() && sel.start <= re && sel.end >= rs && !(sel.start == re && !last_row) {
                    let (a, b) = (sel.start.max(rs), sel.end.min(re));
                    let x0 = self.x_of(line, &layout, a);
                    let x1 = self.x_of(line, &layout, b) + if sel.end > le && last_row { char_w } else { px(0.) };
                    frame.under.push((Bounds::new(point(left + x0, y), size((x1 - x0).max(px(1.)), lh)), fade(accent, if focused { 0.32 } else { 0.18 })));
                }
                if line == cursor_line && k == cursor_k && focused {
                    let x = self.x_of(line, &layout, self.head);
                    frame.cursor = Some(Bounds::new(point(left + x, y + px(2.)), size(px(2.), lh - px(4.))));
                }
                if k == 0 && !self.plain {
                    let number = window.text_system().shape_line(
                        SharedString::from((line + 1).to_string()),
                        px(FONT_SIZE - 1.),
                        &[TextRun { len: (line + 1).to_string().len(), font: gpui::font(mono_font()), color: if line == cursor_line { theme_text } else { fade(muted, 0.7) }, background_color: None, underline: None, strikethrough: None }],
                        None,
                    );
                    frame.numbers.push((point(bounds.left() + gutter - px(10.) - number.width, y + (lh - px(FONT_SIZE)) / 2. - px(1.)), number));
                }
                let clip = wrapping.then(|| Bounds::new(point(text_left, y), size(row_w, lh)));
                frame.texts.push((point(left, y + (lh - px(FONT_SIZE)) / 2. - px(1.)), layout.clone(), clip));
                row += 1;
            }
            self.layout.lines.push((line, layout));
        }
        // Nothing typed: the hint.
        if self.text.is_empty()
            && let Some(hint) = self.placeholder.clone()
        {
            let len = hint.len();
            let line = window.text_system().shape_line(hint, px(FONT_SIZE), &[TextRun { len, font: gpui::font(mono_font()), color: fade(muted, 0.6), background_color: None, underline: None, strikethrough: None }], None);
            frame.texts.push((point(text_left + px(2.), origin_y + (lh - px(FONT_SIZE)) / 2. - px(1.)), line, None));
        }
        self.caret = frame.cursor;
        frame.gutter = Bounds::new(bounds.origin, size(gutter, bounds.size.height));
        frame.text_clip = Bounds::new(point(bounds.left() + gutter, bounds.top()), size(bounds.size.width - gutter, bounds.size.height));
        frame.accent = accent;
        frame.hbar = self.layout.hbar.map(|(_, thumb, _)| (thumb, fade(g.text, if self.hbar_grab.is_some() || self.over_hbar { 0.45 } else { 0.25 })));
        frame.hbar_held = self.hbar_grab.is_some();
        // The text's cursor over the text only: an arrow over the line numbers and the scroll bar (not
        // while a selection is drawn through them).
        if !self.selecting {
            let bar = self.layout.hbar.map(|(track, ..)| track);
            let gutter = (gutter > px(0.)).then_some(frame.gutter);
            frame.arrows = gutter.into_iter().chain(bar).map(|b| window.insert_hitbox(b, HitboxBehavior::Normal)).collect();
        }
        frame
    }
}

#[derive(Default)]
struct Frame {
    line_h: Pixels,
    /// The sideways scroll bar's thumb.
    hbar: Option<(Bounds<Pixels>, Hsla)>,
    hbar_held: bool,
    /// Where the pointer is an arrow.
    arrows: Vec<Hitbox>,
    gutter: Bounds<Pixels>,
    text_clip: Bounds<Pixels>,
    under: Vec<(Bounds<Pixels>, Hsla)>,
    numbers: Vec<(Point<Pixels>, ShapedLine)>,
    /// Each row, and the part of it shown when lines wrap.
    texts: Vec<(Point<Pixels>, ShapedLine, Option<Bounds<Pixels>>)>,
    cursor: Option<Bounds<Pixels>>,
    accent: Hsla,
}

impl EntityInputHandler for CodeEditor {
    fn text_for_range(&mut self, range: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.range_from_utf16(&range);
        actual.replace(self.range_to_utf16(&range));
        Some(self.text[range].to_owned())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selection()), reversed: self.head < self.anchor })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let range = range.as_ref().map(|r| self.range_from_utf16(r)).or(self.marked.clone()).unwrap_or(self.selection());
        let text = text.replace("\r\n", "\n");
        self.replace(range, &text, None, cx);
    }

    fn replace_and_mark_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        let range = range.as_ref().map(|r| self.range_from_utf16(r)).or(self.marked.clone()).unwrap_or(self.selection());
        self.text.replace_range(range.clone(), text);
        self.index();
        self.marked = (!text.is_empty()).then(|| range.start..range.start + text.len());
        let sel = selected.as_ref().map(|r| self.range_from_utf16(r)).map(|r| r.start + range.start..r.end + range.start).unwrap_or_else(|| range.start + text.len()..range.start + text.len());
        (self.anchor, self.head) = (sel.start, sel.end);
        self.revision += 1;
        cx.notify();
    }

    fn bounds_for_range(&mut self, range: Range<usize>, _: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range);
        let (line, k) = self.row_of(range.start);
        let layout = self.laid_out(line)?.clone();
        let b = self.layout.bounds?;
        let lh = self.layout.line_h;
        let y = b.top() + px(PAD_Y) - self.scroll.y + lh * (self.first_row(line) + k) as f32;
        let x = b.left() + self.layout.text_x - self.scroll.x - self.x_of(line, &layout, self.rows_of(line)[k]);
        let end = range.end.min(self.line_end(line));
        Some(Bounds::from_corners(point(x + self.x_of(line, &layout, range.start), y), point(x + self.x_of(line, &layout, end), y + lh)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let i = self.index_at(p, window, cx);
        Some(self.to_utf16(i))
    }
}

impl Render for CodeEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let g = cx.global::<Look>().glass.clone();
        div()
            .id("code")
            .track_focus(&self.focus)
            .size_full()
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus);
                    // Outside the selection: the cursor goes there first.
                    let at = this.index_at(ev.position, window, cx);
                    if !this.selection().contains(&at) {
                        this.move_to(at, false, cx);
                    }
                    cx.emit(CodeEvent::Menu(ev.position));
                }),
            )
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.selecting = false;
                    this.hbar_grab = None;
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if std::mem::take(&mut this.selecting) | this.hbar_grab.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !over && std::mem::take(&mut this.over_hbar) {
                    cx.notify();
                }
            }))
            .on_scroll_wheel(cx.listener(Self::on_scroll))
            .child(
                canvas(
                    {
                        let entity = entity.clone();
                        move |bounds, window, cx| entity.update(cx, |e, cx| e.prepare(bounds, window, cx))
                    },
                    move |bounds, frame: Frame, window, cx| {
                        let focus = entity.read(cx).focus.clone();
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                        for hitbox in &frame.arrows {
                            window.set_cursor_style(CursorStyle::Arrow, hitbox);
                        }
                        // Held, the scroll bar keeps the arrow wherever the pointer goes.
                        if frame.hbar_held {
                            window.set_window_cursor_style(CursorStyle::Arrow);
                        }
                        if frame.gutter.size.width > px(0.) {
                            window.paint_quad(fill(frame.gutter, fade(g.hover, 0.5)));
                        }
                        window.with_content_mask(Some(gpui::ContentMask { bounds: frame.text_clip }), |window| {
                            for (b, c) in &frame.under {
                                window.paint_quad(fill(*b, *c));
                            }
                            for (at, line, clip) in &frame.texts {
                                match clip {
                                    Some(c) => window.with_content_mask(Some(gpui::ContentMask { bounds: *c }), |window| {
                                        let _ = line.paint(*at, frame.line_h, window, cx);
                                    }),
                                    None => {
                                        let _ = line.paint(*at, frame.line_h, window, cx);
                                    }
                                }
                            }
                            if let Some(c) = frame.cursor {
                                window.paint_quad(fill(c, frame.accent));
                            }
                        });
                        window.with_content_mask(Some(gpui::ContentMask { bounds: frame.gutter }), |window| {
                            for (at, line) in &frame.numbers {
                                let _ = line.paint(*at, frame.line_h, window, cx);
                            }
                        });
                        if let Some((thumb, color)) = frame.hbar {
                            window.paint_quad(fill(thumb, color).corner_radii(px(3.)));
                        }
                    },
                )
                .size_full(),
            )
    }
}

fn fade(c: Hsla, alpha: f32) -> Hsla {
    Hsla { a: c.a * alpha, ..c }
}

#[cfg(test)]
mod tests {
    use super::wrap_line;

    #[test]
    fn wraps_after_spaces_else_at_the_column() {
        // "hello world foo" in 8 columns: "hello " / "world " / "foo".
        assert_eq!(wrap_line("hello world foo", 8, 4), vec![6, 12]);
        // No space: cut at the column.
        assert_eq!(wrap_line("abcdefghij", 4, 4), vec![4, 8]);
        // Short enough: one row.
        assert!(wrap_line("short", 8, 4).is_empty());
        // A tab counts to the next stop.
        assert_eq!(wrap_line("\tabcdef", 6, 4), vec![1]);
    }
}
