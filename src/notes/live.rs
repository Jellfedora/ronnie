//! How a note is laid out, without drawing it: each of its lines, its size and what it shows of its
//! Markdown. The lines touched by the selection (or all of them, as Markdown) show their marks, dimmed;
//! the others are rendered, their marks hidden (they stay in the text) and drawn instead: bullets, task
//! circles, quote bars, rules, blocks of code, tables, images, file chips. Places are bytes of the text.

use std::ops::Range;

use super::md::{self, Line as MdLine, Role, cells_of, heading, image_src, is_file, list_marker, md_link, structure};

/// Text size in the note.
pub const BODY: f32 = 15.0;
pub const TABLE_ROW_H: f32 = 32.0;
pub const IMAGE_MAX_H: f32 = 420.0;

/// A color of the theme.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tint {
    Text,
    Muted,
    /// The marks shown on the lines being edited.
    Dim,
    Accent,
    /// `code` in a line.
    Code,
}

/// What a piece of text is behind.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Bg {
    None,
    /// `code` in a line.
    Inline,
    /// A line of a block of code, shown as Markdown.
    Block,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Style {
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    pub tint: Tint,
    pub underline: bool,
    pub strike: bool,
    pub bg: Bg,
    /// A Markdown mark of a rendered line: in the text, not shown.
    pub hidden: bool,
}

impl Style {
    fn new(size: f32, tint: Tint) -> Self {
        Style { size, bold: false, italic: false, mono: false, tint, underline: false, strike: false, bg: Bg::None, hidden: false }
    }

    fn hidden() -> Self {
        Style { hidden: true, ..Style::new(BODY, Tint::Text) }
    }
}

/// A piece of a line: some of its text, or room left (in points) before what follows.
#[derive(Clone, PartialEq, Debug)]
pub enum Piece {
    Text(Range<usize>, Style),
    Gap(f32),
}

/// A line of the note as laid out.
#[derive(Clone, Debug)]
pub struct Line {
    /// Its text (before its line break), and where the next line starts.
    pub src: Range<usize>,
    #[allow(dead_code)]
    pub next: usize,
    /// The size of its text, and the height of each of its rows.
    pub size: f32,
    pub row_h: f32,
    /// Room before its text (lists, quotes, code), every row.
    pub lead: f32,
    pub pieces: Vec<Piece>,
    /// A height of its own, whatever its text (a table's row, a hidden fence, a rule).
    pub fixed: Option<f32>,
    /// An image shown under it: its address, and where it starts below the line's top.
    pub image: Option<(String, f32)>,
}

impl Line {
    /// Whether it shows no text at all.
    pub fn blank(&self) -> bool {
        self.pieces.iter().all(|p| matches!(p, Piece::Text(_, s) if s.hidden) || matches!(p, Piece::Gap(_)))
    }
}

/// A table's cell: its text's place, and its text.
pub type Cell = (Range<usize>, String);

/// What is drawn over (or under) the text where the marks are hidden.
#[derive(Clone, Debug, PartialEq)]
pub enum Deco {
    /// Where the item's text starts.
    Bullet { at: usize, level: usize },
    /// `mark`: the byte between the brackets.
    Task { at: usize, mark: usize, done: bool },
    /// The lines from the one holding `from` to the one holding `to`.
    Quote { from: usize, to: usize },
    Rule { at: usize },
    Code { from: usize, to: usize },
    Image { at: usize, end: usize, src: String },
    /// Each row: where its line starts, and its cells.
    Table { index: usize, rows: Vec<(usize, Vec<Cell>)> },
}

#[derive(Clone, Default, Debug)]
pub struct Live {
    pub lines: Vec<Line>,
    pub decos: Vec<Deco>,
    /// The links of the rendered lines: their places and addresses.
    pub links: Vec<(Range<usize>, String)>,
}

/// A line being built, with the room to leave before the next text.
#[derive(Default)]
struct Builder {
    pieces: Vec<Piece>,
}

impl Builder {
    fn put(&mut self, range: Range<usize>, style: Style) {
        if !range.is_empty() {
            self.pieces.push(Piece::Text(range, style));
        }
    }

    fn gap(&mut self, w: f32) {
        self.pieces.push(Piece::Gap(w));
    }
}

/// Lays out the note: the lines touched by `active`, or all of them when `raw`, show their Markdown,
/// its marks dimmed; the others are rendered, their marks hidden. `titled`: its first line is a title
/// (a note; not: a description elsewhere).
pub fn live(text: &str, active: Option<Range<usize>>, raw: bool, titled: bool) -> Live {
    let lines = structure(text);
    let touched = |l: &MdLine| active.as_ref().is_some_and(|a| l.start <= a.end && a.start <= l.end);
    // Tables stay tables: their cells are edited in place.
    let shown: Vec<bool> = lines.iter().map(|l| raw || (!matches!(l.role, Role::Table | Role::Separator) && lines[l.block.clone()].iter().any(touched))).collect();
    let mut tables = 0;
    let title = if titled { lines.iter().position(|l| l.role == Role::Text && !text[l.start..l.end].trim().is_empty()) } else { None };

    let lh = BODY * 1.5;
    let body = Style::new(BODY, Tint::Text);
    let dim = Style::new(BODY, Tint::Dim);
    let mono = |tint: Tint| Style { mono: true, ..Style::new(BODY - 2.0, tint) };
    let marker = Style { bold: true, ..Style::new(BODY, Tint::Accent) };

    let mut out = Vec::with_capacity(lines.len());
    let mut decos = Vec::new();
    let mut links = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let hide = !shown[i];
        let content = &text[l.start..l.end];
        let indent = content.len() - content.trim_start().len();
        let item = &content[indent..];
        let at = l.start + indent;
        let mut b = Builder::default();
        let mut scratch = Vec::new();
        let sink = if hide { &mut links } else { &mut scratch };
        let mut line = Line { src: l.start..l.end, next: l.next, size: BODY, row_h: lh, lead: 0.0, pieces: Vec::new(), fixed: None, image: None };
        match l.role {
            Role::Code if hide => {
                line.lead = 14.0;
                line.row_h = BODY * 1.45;
                line.size = BODY - 2.0;
                b.put(l.start..l.end, mono(Tint::Text));
            }
            Role::Code => {
                line.size = BODY - 2.0;
                b.put(l.start..l.end, Style { bg: Bg::Block, ..mono(Tint::Text) });
            }
            Role::Fence if hide => {
                if i == l.block.start {
                    let last = l.block.end - 1;
                    decos.push(Deco::Code { from: l.start, to: lines[last].end });
                }
                line.fixed = Some(10.0);
                b.put(l.start..l.end, Style::hidden());
            }
            Role::Fence => {
                line.size = BODY - 2.0;
                b.put(l.start..l.end, mono(Tint::Dim));
            }
            Role::Table | Role::Separator if hide => {
                if i == l.block.start {
                    let rows = l.block.clone().filter(|k| lines[*k].role == Role::Table).map(|k| (lines[k].start, cells_of(text, lines[k].start..lines[k].end).into_iter().map(|(_, c)| (c.clone(), text[c].to_owned())).collect())).collect();
                    decos.push(Deco::Table { index: tables, rows });
                    tables += 1;
                }
                line.fixed = Some(if l.role == Role::Separator { 3.0 } else { TABLE_ROW_H });
                b.put(l.start..l.end, Style::hidden());
            }
            Role::Table | Role::Separator => {
                line.size = BODY - 2.0;
                b.put(l.start..l.end, mono(Tint::Text));
            }
            Role::Text if item.is_empty() => b.put(l.start..l.end, body),
            Role::Text if title == Some(i) => {
                let marks = at + (item.len() - item.trim_start_matches('#').trim_start().len());
                let f = |tint| Style { bold: true, ..Style::new(27.0, tint) };
                let m = if hide { Style::hidden() } else { f(Tint::Dim) };
                line.size = 27.0;
                line.row_h = 34.0;
                b.put(l.start..marks, m);
                inline(&mut b, text, marks..l.end, f(Tint::Text), Some(m), sink);
            }
            Role::Text => {
                if let Some(src) = image_src(item) {
                    decos.push(Deco::Image { at: l.start, end: l.end, src: src.to_owned() });
                    line.image = Some((src.to_owned(), if hide { 0.0 } else { lh }));
                    b.put(l.start..l.end, if hide { Style::hidden() } else { dim });
                } else if let Some(level) = heading(item) {
                    let size = [22.0, 19.0, 16.5, BODY, BODY, BODY][level - 1];
                    let f = |tint| Style { bold: true, ..Style::new(size, tint) };
                    let m = if hide { Style::hidden() } else { f(Tint::Dim) };
                    line.size = size;
                    line.row_h = size * 1.5;
                    b.put(l.start..at + level + 1, m);
                    inline(&mut b, text, at + level + 1..l.end, f(Tint::Text), Some(m), sink);
                } else if item.len() >= 3 && b"-*_".iter().any(|c| item.bytes().all(|x| x == *c)) {
                    if hide {
                        decos.push(Deco::Rule { at: l.start });
                        line.fixed = Some(22.0);
                        b.put(l.start..l.end, Style::hidden());
                    } else {
                        b.put(l.start..l.end, dim);
                    }
                } else if item.starts_with('>') {
                    let quote = Style { italic: true, ..Style::new(BODY, Tint::Muted) };
                    if hide {
                        let marks = at + 1 + usize::from(item.as_bytes().get(1) == Some(&b' '));
                        decos.push(Deco::Quote { from: l.start, to: l.end });
                        line.lead = 18.0;
                        b.put(l.start..marks, Style::hidden());
                        inline(&mut b, text, marks..l.end, quote, Some(Style::hidden()), sink);
                    } else {
                        b.put(l.start..at + 1, Style::new(BODY, Tint::Accent));
                        inline(&mut b, text, at + 1..l.end, quote, Some(dim), sink);
                    }
                } else {
                    let (len, checked) = list_marker(item);
                    let level = content[..indent].chars().map(|c| if c == '\t' { 2 } else { 1 }).sum::<usize>() / 2;
                    let base = if checked == Some(true) { Style { strike: true, ..Style::new(BODY, Tint::Muted) } } else { body };
                    let m = if hide { Style::hidden() } else { dim };
                    let after = at + len;
                    if len == 0 {
                        inline(&mut b, text, l.start..l.end, body, Some(m), sink);
                    } else if !hide {
                        b.put(l.start..after, marker);
                        inline(&mut b, text, after..l.end, base, Some(m), sink);
                    } else {
                        let indent_w = level as f32 * 22.0;
                        if let Some(done) = checked {
                            decos.push(Deco::Task { at: after, mark: at + 3, done });
                            line.lead = indent_w + 28.0;
                            b.put(l.start..after, Style::hidden());
                        } else if item.as_bytes()[0].is_ascii_digit() {
                            line.lead = indent_w + 2.0;
                            b.put(l.start..at, Style::hidden());
                            b.put(at..after, marker);
                        } else {
                            decos.push(Deco::Bullet { at: after, level });
                            line.lead = indent_w + 22.0;
                            b.put(l.start..after, Style::hidden());
                        }
                        inline(&mut b, text, after..l.end, base, Some(m), sink);
                    }
                }
            }
        }
        line.pieces = b.pieces;
        out.push(line);
    }
    Live { lines: out, decos, links }
}

/// One line rendered (a table's cell): its pieces, the marks gone, and its links.
pub fn rich(text: &str, base: Style) -> (Vec<Piece>, Vec<(Range<usize>, String)>) {
    let mut b = Builder::default();
    let mut links = Vec::new();
    inline(&mut b, text, 0..text.len(), base, None, &mut links);
    (b.pieces, links)
}

/// The text of one line: **bold**, *italics*, `code`, ~~struck~~ and links, their marks in `marks`
/// (dimmed, or hidden), or dropped when None. The links are listed in `links`.
fn inline(b: &mut Builder, text: &str, range: Range<usize>, base: Style, marks: Option<Style>, links: &mut Vec<(Range<usize>, String)>) {
    let s = &text[range.clone()];
    let off = range.start;
    let bytes = s.as_bytes();
    let hidden = marks.is_some_and(|m| m.hidden);
    let link_style = Style { tint: Tint::Accent, underline: true, ..base };
    let (mut i, mut plain) = (0, 0);
    while i < bytes.len() {
        let rest = &s[i..];
        // (marks before, the inside's length, marks after, the inside's style, a link's address)
        let span: Option<(usize, usize, usize, Style, Option<String>)> = if rest.starts_with("**") || rest.starts_with("__") {
            rest[2..].find(&rest[..2]).filter(|n| *n > 0).map(|n| (2, n, 2, Style { bold: true, ..base }, None))
        } else if let Some(after) = rest.strip_prefix("~~") {
            after.find("~~").filter(|n| *n > 0).map(|n| (2, n, 2, Style { strike: true, ..base }, None))
        } else if bytes[i] == b'`' {
            rest[1..].find('`').filter(|n| *n > 0).map(|n| (1, n, 1, Style { mono: true, size: base.size - 1.5, bg: Bg::Inline, tint: Tint::Code, bold: false, italic: false, ..base }, None))
        } else if let Some((front, label, back, url)) = md_link(rest) {
            let style = if is_file(url) { Style { tint: Tint::Accent, ..base } } else { link_style };
            Some((front, label, back, style, Some(url.to_owned())))
        } else if (bytes[i] == b'*' || (bytes[i] == b'_' && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()))) && bytes.get(i + 1).is_some_and(|c| !c.is_ascii_whitespace() && *c != bytes[i]) {
            let mark = bytes[i] as char;
            rest[1..]
                .find(mark)
                .filter(|n| *n > 0 && !rest[1..1 + n].ends_with(' '))
                .filter(|n| mark == '*' || !rest.as_bytes().get(n + 2).is_some_and(|c| c.is_ascii_alphanumeric()))
                .map(|n| (1, n, 1, Style { italic: true, ..base }, None))
        } else if (rest.starts_with("http://") || rest.starts_with("https://")) && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let n = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let n = n - (rest[..n].len() - rest[..n].trim_end_matches([')', '.', ',', ';']).len());
            Some((0, n, 0, link_style, Some(rest[..n].to_owned())))
        } else {
            None
        };
        match span {
            Some((front, inner, back, style, link)) => {
                b.put(off + plain..off + i, base);
                // A file: room for its clip.
                let chip = hidden && link.as_deref().is_some_and(is_file);
                if chip {
                    b.gap(21.0);
                }
                if let Some(m) = marks {
                    b.put(off + i..off + i + front, m);
                }
                let inside = off + i + front..off + i + front + inner;
                b.put(inside.clone(), style);
                if let Some(url) = link {
                    links.push((inside, url));
                }
                if let Some(m) = marks {
                    b.put(off + i + front + inner..off + i + front + inner + back, m);
                }
                if chip {
                    b.gap(9.0);
                }
                i += front + inner + back;
                plain = i;
            }
            None => i += rest.chars().next().map_or(1, char::len_utf8),
        }
    }
    b.put(off + plain..range.end, base);
}

/// An image's size in a column `width` wide.
pub fn fit(size: (f32, f32), width: f32) -> (f32, f32) {
    let k = (width / size.0.max(1.0)).min(IMAGE_MAX_H / size.1.max(1.0)).min(1.0);
    (size.0 * k, size.1 * k)
}

/// The tables of a text, as cells by row (for drawing them without the note's layout).
pub fn table_rows(text: &str, index: usize) -> Option<Vec<Vec<String>>> {
    md::table_cells(text, index).map(|(_, mut lines)| {
        if lines.len() > 1 {
            lines.remove(1);
        }
        lines
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pieces' text, in order: every byte of each line in exactly one piece.
    fn covered(text: &str, live: &Live) -> String {
        let mut out = String::new();
        for (k, line) in live.lines.iter().enumerate() {
            let mut at = line.src.start;
            for p in &line.pieces {
                if let Piece::Text(r, _) = p {
                    assert_eq!(r.start, at, "line {k}: a hole or an overlap");
                    at = r.end;
                    out.push_str(&text[r.clone()]);
                }
            }
            assert_eq!(at, line.src.end.max(line.src.start), "line {k} not all there");
            out.push_str(&text[line.src.end..line.next]);
        }
        out
    }

    #[test]
    fn markdown_keeps_every_byte() {
        let text = "# Titre\nun **gras** et *ital* `code` ~~non~~ https://x.y\n- [x] fait\n```\nlet a = 1;\n```\n> cité\n## Sous-titre\nsnake_case_name é";
        let text = &format!("{text}\n| a | b |\n|---|---|\n| 1 | 2 |\n![i](notes-files/x.png)\n- [ ] [doc](notes-files/d.pdf)\n> q\n---\n1. un\n");
        for (active, raw) in [(None, true), (None, false), (Some(10..12), false)] {
            assert_eq!(&covered(text, &live(text, active, raw, true)), text);
        }
        let rendered = live(text, Some(10..12), false, true);
        let kinds: Vec<String> = rendered.decos.iter().map(|d| format!("{d:?}").split([' ', '{']).next().unwrap_or_default().to_owned()).collect();
        assert_eq!(kinds, ["Task", "Code", "Quote", "Table", "Image", "Task", "Quote", "Rule"]);
        assert_eq!(rendered.links.iter().map(|(_, u)| u.as_str()).collect::<Vec<_>>(), ["notes-files/d.pdf"]);
        // The line being edited (the second) shows its marks; the rendered ones hide them.
        let style = |at: usize| rendered.lines.iter().flat_map(|l| &l.pieces).find_map(|p| if let Piece::Text(r, s) = p { (r.start <= at && at < r.end).then_some(*s) } else { None });
        assert!(!style(text.find("**").unwrap()).unwrap().hidden);
        assert!(style(text.find("- [x]").unwrap()).unwrap().hidden);
        assert_eq!(rendered.lines[0].size, 27.0);
    }

    #[test]
    fn rendering_drops_the_marks() {
        let s = "un **gras** et `code` https://x.y/a).";
        let (pieces, links) = rich(s, Style::new(BODY, Tint::Text));
        let shown: String = pieces.iter().filter_map(|p| if let Piece::Text(r, _) = p { Some(&s[r.clone()]) } else { None }).collect();
        assert_eq!(shown, "un gras et code https://x.y/a).");
        assert_eq!(links, vec![(22..35, "https://x.y/a".to_owned())]);
    }
}
