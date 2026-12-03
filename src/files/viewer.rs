//! Viewer of files too big (its state, without interface) to edit (logs, dumps: any size). Only a window of a few MB around what is
//! on screen is kept; moving through the file reads the part needed. Search goes through the file part
//! by part, and "follow" shows what is added at the end as it comes (like `tail -f`).

use std::time::{Duration, Instant};

use crate::codetext::Syntax;
use crate::sftp::MAX_RANGE;

/// Bytes kept around the place shown.
const WINDOW: u64 = 4 * 1024 * 1024;
/// Longest part of a line shown (minified files can have a single line of many MB).
pub(crate) const LINE_MAX: usize = 20_000;

/// What the viewer asks the file manager for.
pub(crate) struct RangeRequest {
    pub offset: u64,
    pub len: u64,
    pub tail: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Want {
    /// The window around this offset.
    At(u64),
    /// The end of the file.
    Tail,
    /// A part to search, from this offset (forward) or up to it (backward).
    Search(u64, bool),
}

/// After a jump, `top` is moved to a line's start: the next one, or the one it is in.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Align {
    Next,
    Containing,
}

pub(crate) struct Find {
    pub(crate) query: String,
    pub(crate) case: bool,
    pub(crate) focus: bool,
    /// A search going through the file: where it is.
    pub(crate) searching: Option<(u64, bool)>,
    /// The match shown (byte range).
    pub(crate) found: Option<(u64, u64)>,
    pub(crate) missed: bool,
}

pub(crate) struct Viewer {
    pub(crate) remote: bool,
    pub(crate) path: String,
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) win_start: u64,
    pub(crate) win: Vec<u8>,
    pub(crate) loaded: bool,
    /// Byte offset of the first line on screen (a line's start once aligned).
    pub(crate) top: u64,
    pub(crate) align: Option<Align>,
    /// The end: after it is read, show its last lines.
    pub(crate) at_end: bool,
    pub(crate) want: Option<Want>,
    pub(crate) in_flight: Option<Want>,
    pub(crate) follow: bool,
    pub(crate) last_tail: Instant,
    pub(crate) scroll_x: f32,
    pub(crate) wheel: f32,
    pub(crate) rows: usize,
    pub(crate) find: Option<Find>,
    pub(crate) error: Option<String>,
    pub(crate) syntax: &'static Syntax,
    /// Editable (not bigger than the editor's limit).
    pub(crate) editable: bool,
}

impl Viewer {
    pub(crate) fn new(remote: bool, path: String, name: String, size: u64) -> Self {
        Self {
            remote,
            syntax: Syntax::detect(&name),
            path,
            name,
            size,
            win_start: 0,
            win: Vec::new(),
            loaded: false,
            top: 0,
            align: None,
            at_end: false,
            want: Some(Want::At(0)),
            in_flight: None,
            follow: false,
            last_tail: Instant::now(),
            scroll_x: 0.0,
            wheel: 0.0,
            rows: 40,
            find: None,
            error: None,
            editable: size <= crate::sftp::MAX_EDIT,
        }
    }

    pub(crate) fn win_end(&self) -> u64 {
        self.win_start + self.win.len() as u64
    }

    /// The next part to read, if any (one at a time).
    pub(crate) fn take_request(&mut self) -> Option<RangeRequest> {
        if self.in_flight.is_some() {
            return None;
        }
        if self.follow && self.want.is_none() && self.last_tail.elapsed() > Duration::from_secs(1) {
            self.want = Some(Want::Tail);
        }
        let want = self.want.take()?;
        self.in_flight = Some(want);
        Some(match want {
            Want::At(o) => RangeRequest { offset: o.saturating_sub(WINDOW / 2), len: WINDOW, tail: false },
            Want::Tail => RangeRequest { offset: 0, len: WINDOW, tail: true },
            Want::Search(o, true) => RangeRequest { offset: o, len: MAX_RANGE, tail: false },
            Want::Search(o, false) => RangeRequest { offset: o.saturating_sub(MAX_RANGE), len: MAX_RANGE.min(o), tail: false },
        })
    }

    /// A part arrived: (offset, bytes, file size now).
    pub(crate) fn range_arrived(&mut self, result: Result<(u64, Vec<u8>, u64), String>) {
        let Some(what) = self.in_flight.take() else { return };
        let (offset, data, size) = match result {
            Ok(r) => r,
            Err(e) => {
                self.error = Some(e);
                self.follow = false;
                if let Some(f) = &mut self.find {
                    f.searching = None;
                }
                return;
            }
        };
        self.size = size;
        match what {
            Want::Search(from, forward) => {
                self.search_part(offset, &data, from, forward);
            }
            Want::Tail => {
                self.last_tail = Instant::now();
                // Following: only when something was added (or the first time), keeping the view still otherwise.
                let grew = offset + data.len() as u64 != self.win_end() || !self.loaded;
                (self.win_start, self.win, self.loaded) = (offset, data, true);
                if grew || self.at_end {
                    self.show_end();
                }
            }
            Want::At(_) => {
                (self.win_start, self.win, self.loaded) = (offset, data, true);
                self.top = self.top.clamp(self.win_start, self.win_end());
                match self.align.take() {
                    Some(Align::Next) if self.top > 0 && self.byte(self.top - 1) != Some(b'\n') => {
                        self.top = self.next_line(self.top).unwrap_or(self.top);
                    }
                    Some(Align::Containing) => self.top = self.line_start(self.top),
                    _ => {}
                }
                if self.at_end {
                    self.show_end();
                }
            }
        }
    }

    pub(crate) fn byte(&self, at: u64) -> Option<u8> {
        at.checked_sub(self.win_start).and_then(|i| self.win.get(i as usize)).copied()
    }

    /// Start of the line after the one at `at` (None: not in the window).
    pub(crate) fn next_line(&self, at: u64) -> Option<u64> {
        let i = at.checked_sub(self.win_start)? as usize;
        self.win.get(i..)?.iter().position(|b| *b == b'\n').map(|p| at + p as u64 + 1)
    }

    /// Start of the line `at` is in (the window's start if it doesn't say).
    pub(crate) fn line_start(&self, at: u64) -> u64 {
        let i = (at.saturating_sub(self.win_start) as usize).min(self.win.len());
        match self.win[..i].iter().rposition(|b| *b == b'\n') {
            Some(p) => self.win_start + p as u64 + 1,
            None => self.win_start,
        }
    }

    /// The last lines of the file on screen.
    pub(crate) fn show_end(&mut self) {
        self.at_end = false;
        let mut at = self.win_end();
        // The file's last "\n" doesn't start an empty line on screen.
        if at > self.win_start && self.byte(at - 1) == Some(b'\n') {
            at -= 1;
        }
        for _ in 0..self.rows.saturating_sub(2) {
            let start = self.line_start(at);
            if start == self.win_start {
                at = start;
                break;
            }
            at = start - 1;
        }
        self.top = self.line_start(at);
    }

    /// Scrolls by `n` lines (negative: up).
    pub(crate) fn scroll_lines(&mut self, n: i64) {
        for _ in 0..n.unsigned_abs() {
            if n > 0 {
                match self.next_line(self.top) {
                    Some(next) if next < self.size => self.top = next,
                    Some(_) => break,
                    None => {
                        if self.win_end() < self.size {
                            self.want_at(self.top, None);
                        }
                        break;
                    }
                }
            } else {
                if self.top == 0 {
                    break;
                }
                let start = self.line_start(self.top - 1);
                if start == self.win_start && self.win_start > 0 {
                    self.want_at(self.top, None);
                    break;
                }
                self.top = start;
            }
        }
        // Near the window's edges: read around the new place ahead of time.
        let margin = WINDOW / 8;
        if (self.top.saturating_sub(self.win_start) < margin && self.win_start > 0) || (self.win_end().saturating_sub(self.top) < margin && self.win_end() < self.size) {
            self.want_at(self.top, None);
        }
    }

    pub(crate) fn want_at(&mut self, offset: u64, align: Option<Align>) {
        if self.in_flight.is_none() || align.is_some() {
            self.want = Some(Want::At(offset));
        }
        if align.is_some() {
            self.align = align;
        }
    }

    /// Jumps to a byte offset (scroll bar, search), showing its line.
    pub(crate) fn jump(&mut self, offset: u64, align: Align) {
        self.top = offset.min(self.size);
        if offset >= self.win_start && offset <= self.win_end() && (offset + WINDOW / 8 < self.win_end() || self.win_end() == self.size) && (offset >= self.win_start + WINDOW / 8 || self.win_start == 0) {
            self.top = match align {
                Align::Next if self.top > 0 && self.byte(self.top - 1) != Some(b'\n') => self.next_line(self.top).unwrap_or(self.top),
                Align::Containing => self.line_start(self.top),
                _ => self.top,
            };
        } else {
            self.want_at(offset, Some(align));
        }
    }

    pub(crate) fn open_find(&mut self) {
        match &mut self.find {
            Some(f) => f.focus = true,
            None => self.find = Some(Find { query: String::new(), case: false, focus: true, searching: None, found: None, missed: false }),
        }
    }

    /// Starts a search from the match shown (or the top of the screen).
    pub(crate) fn search(&mut self, forward: bool) {
        let top = self.top;
        let Some(f) = &mut self.find else { return };
        if f.query.is_empty() {
            return;
        }
        f.missed = false;
        let from = match f.found {
            Some((a, b)) => if forward { b } else { a },
            None => top,
        };
        f.searching = Some((from, forward));
        // The window first; the rest part by part.
        let (start, data) = (self.win_start, std::mem::take(&mut self.win));
        let done = self.search_part(start, &data, from, forward);
        self.win = data;
        if !done {
            let f = self.find.as_mut().unwrap();
            let next = if forward { self.win_start + self.win.len() as u64 } else { self.win_start };
            let next = if forward { next.max(from) } else { next.min(from) };
            f.searching = Some((next, forward));
            self.want = Some(Want::Search(next, forward));
        }
    }

    /// Searches `data` (at `offset`) for the query after `from` (forward) or before it. Returns whether
    /// the search is over (found, or the file's end reached).
    pub(crate) fn search_part(&mut self, offset: u64, data: &[u8], from: u64, forward: bool) -> bool {
        let Some(f) = &mut self.find else { return true };
        if f.searching.is_none() {
            return true;
        }
        let query = f.query.as_bytes().to_vec();
        let fold = |b: &[u8]| if f.case { b.to_vec() } else { b.to_ascii_lowercase() };
        let (hay, q) = (fold(data), fold(&query));
        let end = offset + data.len() as u64;
        let found = if forward {
            let skip = from.saturating_sub(offset) as usize;
            hay.get(skip..).and_then(|h| h.windows(q.len()).position(|w| w == q.as_slice())).map(|p| offset + (skip + p) as u64)
        } else {
            let upto = (from.saturating_sub(offset) as usize).min(hay.len());
            hay[..upto].windows(q.len()).rposition(|w| w == q.as_slice()).map(|p| offset + p as u64)
        };
        match found {
            Some(at) => {
                f.found = Some((at, at + query.len() as u64));
                f.searching = None;
                self.jump(at, Align::Containing);
                true
            }
            None if (forward && end >= self.size) || (!forward && offset == 0) => {
                f.searching = None;
                f.missed = true;
                true
            }
            None => {
                // Overlap, for a match across two parts.
                let overlap = query.len().saturating_sub(1) as u64;
                let next = if forward { end.saturating_sub(overlap) } else { offset + overlap };
                f.searching = Some((next, forward));
                self.want = Some(Want::Search(next, forward));
                false
            }
        }
    }

    /// Lines on screen: (start offset, bytes).
    pub(crate) fn visible(&self, rows: usize) -> Vec<(u64, &[u8])> {
        let mut out = Vec::with_capacity(rows);
        // Jumped before the part read (scroll bar): nothing until it's there.
        if self.top < self.win_start {
            return out;
        }
        let mut at = self.top;
        while out.len() < rows && at <= self.win_end() {
            let i = (at - self.win_start) as usize;
            let rest = &self.win[i..];
            match rest.iter().position(|b| *b == b'\n') {
                Some(p) => {
                    out.push((at, &rest[..p]));
                    at += p as u64 + 1;
                }
                None => {
                    // The window's end: the file's last line, or more to read.
                    if self.win_end() >= self.size && !rest.is_empty() {
                        out.push((at, rest));
                    }
                    break;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds the viewer from a file in memory, as the file manager does.
    fn serve(v: &mut Viewer, file: &[u8]) {
        while let Some(r) = v.take_request() {
            let size = file.len() as u64;
            let offset = if r.tail { size.saturating_sub(r.len) } else { r.offset.min(size) };
            let end = (offset + r.len.min(MAX_RANGE)).min(size);
            v.range_arrived(Ok((offset, file[offset as usize..end as usize].to_vec(), size)));
        }
    }

    fn big_file() -> Vec<u8> {
        (0..400_000).map(|i| format!("line {i:06}\n")).collect::<String>().into_bytes()
    }

    #[test]
    fn scrolls_through_a_big_file() {
        let file = big_file();
        let mut v = Viewer::new(false, "x".into(), "x.log".into(), file.len() as u64);
        v.rows = 10;
        serve(&mut v, &file);
        assert_eq!(v.visible(1)[0].1, b"line 000000");
        v.scroll_lines(3);
        assert_eq!(v.visible(1)[0].1, b"line 000003");
        v.scroll_lines(-5);
        assert_eq!(v.visible(1)[0].1, b"line 000000");
        // Far away (past the window): read there, then aligned on a line.
        v.jump(file.len() as u64 / 2 + 5, Align::Next);
        serve(&mut v, &file);
        let first = String::from_utf8(v.visible(1)[0].1.to_vec()).unwrap();
        assert!(first.starts_with("line 2000"), "{first}");
        // Scrolling on and on reads ahead.
        for _ in 0..1000 {
            v.scroll_lines(500);
            serve(&mut v, &file);
        }
        assert!(v.visible(10).last().unwrap().1.starts_with(b"line 3999"));
        // The end.
        v.at_end = true;
        v.want = Some(Want::Tail);
        serve(&mut v, &file);
        let lines = v.visible(10);
        assert_eq!(lines.last().unwrap().1, b"line 399999");
    }

    #[test]
    fn jumps_back_before_the_part_read() {
        let file = big_file();
        let mut v = Viewer::new(false, "x".into(), "x.log".into(), file.len() as u64);
        v.rows = 10;
        v.at_end = true;
        v.want = Some(Want::Tail);
        serve(&mut v, &file);
        assert!(v.win_start > 0);
        // The scroll bar's top: nothing shown until the start of the file is read.
        v.jump(0, Align::Next);
        assert!(v.visible(10).is_empty());
        serve(&mut v, &file);
        assert_eq!(v.visible(1)[0].1, b"line 000000");
    }

    #[test]
    fn searches_the_whole_file() {
        let file = big_file();
        let mut v = Viewer::new(false, "x".into(), "x.log".into(), file.len() as u64);
        serve(&mut v, &file);
        v.open_find();
        v.find.as_mut().unwrap().query = "LINE 3500".into();
        v.search(true);
        serve(&mut v, &file);
        let found = v.find.as_ref().unwrap().found.unwrap();
        assert_eq!(&file[found.0 as usize..found.1 as usize], b"line 3500");
        assert!(v.visible(1)[0].1.starts_with(b"line 3500"));
        // Backward from there: the one before.
        v.find.as_mut().unwrap().query = "line 0000".into();
        v.find.as_mut().unwrap().found = Some(found);
        v.search(false);
        serve(&mut v, &file);
        assert!(v.visible(1)[0].1.starts_with(b"line 0000"));
        v.find.as_mut().unwrap().query = "absent".into();
        v.find.as_mut().unwrap().found = None;
        v.search(true);
        serve(&mut v, &file);
        assert!(v.find.as_ref().unwrap().missed);
    }
}
