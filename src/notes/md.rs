//! The notes' Markdown, without drawing: their lines and blocks (code, tables), the toolbar's changes
//! (prefixes, marks, links, tables, blocks), the cells of tables, the files kept with the notes, titles,
//! previews and dates. Places given in characters are said so; the others are bytes.

use std::ops::Range;
use std::path::{Path, PathBuf};

use chrono::Datelike as _;
use uuid::Uuid;

use super::{FILES_DIR, Prefix, local};
use crate::config;
use crate::i18n::Strings;


/// Claude's answer without the ``` fence it may have put around the whole of it.
pub fn unfenced(answer: &str) -> String {
    let answer = answer.trim();
    let Some(inner) = answer.strip_prefix("```").and_then(|a| a.strip_suffix("```")) else { return answer.to_owned() };
    // The fence's language (```markdown) on its first line.
    inner.split_once('\n').map_or(inner, |(_, rest)| rest).trim().to_owned()
}


/// The images a text shows (`![label](src)` on lines of their own): their sources.
pub fn image_sources(text: &str) -> Vec<&str> {
    text.lines().filter_map(image_src).collect()
}


/// A line of the note.
#[derive(Clone, Debug)]
pub struct Line {
    pub start: usize,
    /// Before its line break.
    pub end: usize,
    /// After its line break.
    pub next: usize,
    pub role: Role,
    /// The lines of the block it belongs to (a table, a block of code), by index; itself otherwise.
    pub block: Range<usize>,
}


#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    Text,
    /// A ``` line, opening or closing a block of code.
    Fence,
    Code,
    Table,
    /// The |---|---| line under a table's headings.
    Separator,
}


/// The note's lines, with the blocks of code and the tables found.
pub fn structure(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut at = 0;
    for l in text.split_inclusive('\n') {
        let next = at + l.len();
        lines.push(Line { start: at, end: at + l.trim_end_matches(['\n', '\r']).len(), next, role: Role::Text, block: 0..0 });
        at = next;
    }
    // The empty line after the last line break (where the cursor can be).
    if text.is_empty() || text.ends_with('\n') {
        lines.push(Line { start: at, end: at, next: at, role: Role::Text, block: 0..0 });
    }
    let content = |l: &Line| text[l.start..l.end].trim_start();
    let n = lines.len();
    let mut i = 0;
    while i < n {
        if content(&lines[i]).starts_with("```") {
            let close = (i + 1..n).find(|k| content(&lines[*k]).starts_with("```"));
            let last = close.unwrap_or(n - 1);
            for (k, line) in lines.iter_mut().enumerate().take(last + 1).skip(i) {
                line.role = if k == i || Some(k) == close { Role::Fence } else { Role::Code };
                line.block = i..last + 1;
            }
            i = last + 1;
            continue;
        }
        if content(&lines[i]).starts_with('|') && i + 1 < n && is_separator(content(&lines[i + 1])) {
            let mut last = i + 1;
            while last + 1 < n && content(&lines[last + 1]).starts_with('|') {
                last += 1;
            }
            for (k, line) in lines.iter_mut().enumerate().take(last + 1).skip(i) {
                line.role = if k == i + 1 { Role::Separator } else { Role::Table };
                line.block = i..last + 1;
            }
            i = last + 1;
            continue;
        }
        lines[i].block = i..i + 1;
        i += 1;
    }
    lines
}


/// "|---|:---:|", under a table's headings.
pub fn is_separator(line: &str) -> bool {
    let line = line.trim();
    line.starts_with('|') && line.contains('-') && line.split('|').map(str::trim).filter(|c| !c.is_empty()).all(|c| c.chars().all(|ch| matches!(ch, '-' | ':')))
}


/// A table's row `line` (bytes): each cell's place between its bars, and its text (an empty place in
/// the middle of an empty cell).
pub fn cells_of(text: &str, line: Range<usize>) -> Vec<(Range<usize>, Range<usize>)> {
    let s = &text[line.clone()];
    let bars: Vec<usize> = s.char_indices().filter(|(i, c)| *c == '|' && (*i == 0 || s.as_bytes()[i - 1] != b'\\')).map(|(i, _)| line.start + i).collect();
    let mut cells = Vec::new();
    for (k, bar) in bars.iter().enumerate() {
        let from = bar + 1;
        let to = bars.get(k + 1).copied().unwrap_or(line.end);
        let inner = &text[from..to];
        if k + 1 == bars.len() && inner.trim().is_empty() {
            break;
        }
        let lead = inner.len() - inner.trim_start().len();
        let content = if inner.trim().is_empty() {
            let mid = from + inner.len().min(1);
            mid..mid
        } else {
            from + lead..from + lead + inner.trim().len()
        };
        cells.push((from..to, content));
    }
    cells
}


/// The table holding byte `at`: its lines.
pub fn table_at(text: &str, at: usize) -> Option<Vec<Line>> {
    let lines = structure(text);
    let i = lines.iter().position(|l| l.start <= at && at <= l.end)?;
    matches!(lines[i].role, Role::Table | Role::Separator).then(|| lines[lines[i].block.clone()].to_vec())
}


/// The note's `index`-th table: where it is (bytes), and its lines' cells, the |---| line second.
pub fn table_cells(text: &str, index: usize) -> Option<(Range<usize>, Vec<Vec<String>>)> {
    let lines = structure(text);
    let first = (0..lines.len()).filter(|k| lines[*k].role == Role::Table && lines[*k].block.start == *k).nth(index)?;
    let block = lines[first].block.clone();
    let range = lines[block.start].start..lines[block.end - 1].end;
    let cells = block.map(|k| cells_of(text, lines[k].start..lines[k].end).into_iter().map(|(_, c)| text[c].to_owned()).collect()).collect();
    Some((range, cells))
}


/// The line of a table holding row `row` (the headings 0, the |---| line skipped).
pub fn line_of(row: usize) -> usize {
    if row == 0 { 0 } else { row + 1 }
}


/// The table's cell at byte `at`: the table (its index in the note), the row and the column.
pub fn cell_at(text: &str, at: usize) -> Option<(usize, usize, usize)> {
    let lines = structure(text);
    let i = lines.iter().position(|l| l.start <= at && at <= l.end)?;
    let line = &lines[i];
    if !matches!(line.role, Role::Table | Role::Separator) {
        return None;
    }
    let table = (0..line.block.start).filter(|k| lines[*k].role == Role::Table && lines[*k].block.start == *k).count();
    let k = i - line.block.start;
    let row = match k {
        0 => 0,
        1 => usize::from(line.block.len() > 2),
        _ => k - 1,
    };
    let row_line = &lines[line.block.start + line_of(row)];
    let col = cells_of(text, row_line.start..row_line.end).iter().rposition(|(slot, _)| slot.start <= at).filter(|_| k != 1).unwrap_or(0);
    Some((table, row, col))
}


pub fn char_range(text: &str, bytes: Range<usize>) -> Range<usize> {
    let start = text[..bytes.start].chars().count();
    start..start + text[bytes].chars().count()
}


/// Tab in a table (at character `cursor`): the next cell's text, or the one before. Past the last
/// cell, a row is added.
pub fn next_cell(text: &mut String, cursor: usize, back: bool) -> Option<Range<usize>> {
    let byte = byte_of(text, cursor);
    let rows = table_at(text, byte)?;
    let cells: Vec<(Range<usize>, Range<usize>)> = rows.iter().filter(|l| l.role == Role::Table).flat_map(|l| cells_of(text, l.start..l.end)).collect();
    let here = cells.iter().rposition(|(slot, _)| slot.start <= byte).unwrap_or(0);
    if back {
        return cells.get(here.saturating_sub(1)).map(|(_, c)| char_range(text, c.clone()));
    }
    if let Some((_, c)) = cells.get(here + 1) {
        return Some(char_range(text, c.clone()));
    }
    let last = rows.last()?;
    let count = cells_of(text, last.start..last.end).len().max(1);
    text.insert_str(last.end, &format!("\n|{}", "  |".repeat(count)));
    let c = text[..last.end].chars().count() + 3;
    Some(c..c)
}


/// The toolbar's table: a new one with its first heading selected; in a table, a row more under the
/// cursor's.
pub fn table(text: &mut String, cursor: usize, column: &str) -> Range<usize> {
    let byte = byte_of(text, cursor);
    if let Some(rows) = table_at(text, byte) {
        let here = rows.iter().position(|l| l.start <= byte && byte <= l.end).unwrap_or(0);
        // On the headings: under the line below them.
        let line = &rows[if here == 0 { 1 } else { here }];
        let count = rows.iter().filter(|l| l.role == Role::Table).map(|l| cells_of(text, l.start..l.end).len()).max().unwrap_or(1).max(1);
        let at = line.end;
        text.insert_str(at, &format!("\n|{}", "  |".repeat(count)));
        let c = text[..at].chars().count() + 3;
        return c..c;
    }
    let names: Vec<String> = (1..=3).map(|k| column.replace("{n}", &k.to_string())).collect();
    let block = format!("| {} |\n| --- | --- | --- |\n|  |  |  |\n|  |  |  |", names.join(" | "));
    let (start, _) = insert_block(text, cursor, &block);
    start + 2..start + 2 + names[0].chars().count()
}


/// Puts `block` on lines of its own at the cursor (character `cursor`): on its line when that is
/// empty, under it otherwise, a line left after it. Returns the characters where it starts and where
/// the cursor goes (the line after it).
pub fn insert_block(text: &mut String, cursor: usize, block: &str) -> (usize, usize) {
    let byte = byte_of(text, cursor);
    let line = line_at(text, byte);
    let (at, before) = if text[line.clone()].trim().is_empty() {
        text.replace_range(line.clone(), "");
        (line.start, "")
    } else {
        (line.end, "\n")
    };
    let after = if text[at..].starts_with('\n') { "" } else { "\n" };
    text.insert_str(at, &format!("{before}{block}{after}"));
    let start = text[..at].chars().count() + before.len();
    (start, start + block.chars().count() + 1)
}


/// Puts `md` in the text at character `cursor`, spaced from the words around. Returns where the
/// cursor goes.
pub fn insert_inline(text: &mut String, cursor: usize, md: &str) -> usize {
    let byte = byte_of(text, cursor);
    let before = if text[..byte].chars().last().is_some_and(|c| !c.is_whitespace()) { " " } else { "" };
    let s = format!("{before}{md} ");
    text.insert_str(byte, &s);
    cursor + s.chars().count()
}


/// `kind` put on (or taken off) each line of the selection (characters). Returns the selection after.
pub fn prefix_lines(text: &mut String, sel: Range<usize>, kind: Prefix) -> Range<usize> {
    let (a, b) = (byte_of(text, sel.start), byte_of(text, sel.end));
    let first = line_at(text, a).start;
    let starts: Vec<usize> = std::iter::once(first).chain(text[first..b].match_indices('\n').map(|(i, _)| first + i + 1).filter(|s| *s < b)).collect();
    if starts.len() <= 1 {
        let c = toggle_prefix(text, sel.start, kind);
        return c..c;
    }
    for start in starts.iter().rev() {
        let c = text[..*start].chars().count();
        toggle_prefix(text, c, kind);
    }
    let from = text[..first].chars().count();
    let len: usize = text[first..].split_inclusive('\n').take(starts.len()).map(str::len).sum();
    let end = first + text[first..first + len].trim_end_matches('\n').len();
    from..text[..end].chars().count()
}


/// Puts `mark` on both sides of the selection (characters), or takes it away when it is there.
/// Returns the selection after.
pub fn wrap(text: &mut String, sel: Range<usize>, mark: &str) -> Range<usize> {
    let (mut a, mut b) = (byte_of(text, sel.start), byte_of(text, sel.end));
    // Not around the spaces selected with the words.
    while a < b && text[a..b].starts_with(char::is_whitespace) {
        a += text[a..].chars().next().map_or(1, char::len_utf8);
    }
    while a < b && text[a..b].ends_with(char::is_whitespace) {
        b -= text[..b].chars().last().map_or(1, char::len_utf8);
    }
    let m = mark.len();
    let start = text[..a].chars().count();
    let inner = text[a..b].chars().count();
    if text[..a].ends_with(mark) && text[b..].starts_with(mark) {
        text.replace_range(b..b + m, "");
        text.replace_range(a - m..a, "");
        return start - m..start - m + inner;
    }
    if b - a >= 2 * m && text[a..b].starts_with(mark) && text[a..b].ends_with(mark) {
        let kept = text[a + m..b - m].to_owned();
        text.replace_range(a..b, &kept);
        return start..start + inner - 2 * m;
    }
    text.insert_str(b, mark);
    text.insert_str(a, mark);
    start + m..start + m + inner
}


/// The selection (characters) made a link's label, or a placeholder label; its address selected, to
/// type. A web address selected becomes the address.
pub fn link(text: &mut String, sel: Range<usize>, label: &str) -> Range<usize> {
    let (a, b) = (byte_of(text, sel.start), byte_of(text, sel.end));
    let selected = text[a..b].trim().to_owned();
    if selected.starts_with("http://") || selected.starts_with("https://") {
        text.replace_range(a..b, &format!("[{label}]({selected})"));
        let start = sel.start + 1;
        return start..start + label.chars().count();
    }
    let label = if selected.is_empty() || selected.contains('\n') { label.to_owned() } else { selected };
    text.replace_range(a..b, &format!("[{label}](https://)"));
    let url = sel.start + label.chars().count() + 3;
    url..url + "https://".len()
}


/// A line that is only an image: its address.
pub fn image_src(line: &str) -> Option<&str> {
    let line = line.trim();
    let (front, label, back, url) = md_link(line)?;
    (front == 2 && front + label + back == line.len()).then_some(url)
}


/// "[label](address)" or "![label](address)" starting `s`: the marks before, the label's length, the
/// marks after, and the address.
pub fn md_link(s: &str) -> Option<(usize, usize, usize, &str)> {
    let front = if s.starts_with("![") {
        2
    } else if s.starts_with('[') {
        1
    } else {
        return None;
    };
    let close = s[front..].find("](")? + front;
    let label = &s[front..close];
    if (label.is_empty() && front == 1) || label.contains(['[', '\n']) {
        return None;
    }
    let from = close + 2;
    let end = s[from..].find(')')? + from;
    let url = &s[from..end];
    if url.is_empty() || url.contains(char::is_whitespace) {
        return None;
    }
    Some((front, close - front, end + 1 - close, url))
}


/// A link to a file kept with the notes.
pub fn is_file(url: &str) -> bool {
    url.strip_prefix(FILES_DIR).is_some_and(|rest| rest.starts_with('/'))
}


pub fn is_image(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    name.contains('.') && matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp")
}


/// Where an image or a file of a note is: one kept with the notes, or a path on this computer.
pub fn resolve(src: &str) -> Option<PathBuf> {
    if let Some(name) = src.strip_prefix(FILES_DIR).and_then(|s| s.strip_prefix('/')) {
        // Only a file of that folder, never a way out of it.
        if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
            return None;
        }
        return config::config_dir().map(|d| d.join(FILES_DIR).join(name));
    }
    let path = PathBuf::from(src.strip_prefix("file://").unwrap_or(src));
    path.is_absolute().then_some(path)
}


/// Copies `path` among the notes' files. Returns its Markdown: an image, or a link to the file.
pub fn attach(path: &Path) -> Result<String, String> {
    if !path.is_file() {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput).to_string());
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stored = store_name(&name);
    let dir = config::config_dir().ok_or("?")?.join(FILES_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::copy(path, dir.join(&stored)).map_err(|e| e.to_string())?;
    Ok(markdown_for(&name, &stored))
}


/// An image pasted: saved as a PNG among the notes' files. Returns its Markdown.
pub fn save_image(image: arboard::ImageData) -> Result<String, String> {
    let rgba = image::RgbaImage::from_raw(image.width as u32, image.height as u32, image.bytes.into_owned()).ok_or("?")?;
    let mut png = std::io::Cursor::new(Vec::new());
    rgba.write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    let stored = store_name("image.png");
    let dir = config::config_dir().ok_or("?")?.join(FILES_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(&stored), png.into_inner()).map_err(|e| e.to_string())?;
    Ok(markdown_for("image", &stored))
}


/// A file's name among the notes' files: unique, and without what would end a Markdown link.
pub fn store_name(name: &str) -> String {
    let safe: String = name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '-' }).collect();
    format!("{}-{}", &Uuid::new_v4().simple().to_string()[..8], if safe.is_empty() { "file".into() } else { safe })
}


pub fn markdown_for(name: &str, stored: &str) -> String {
    let label: String = name.chars().filter(|c| !matches!(c, '[' | ']' | '\n' | '\r')).collect();
    if is_image(stored) { format!("![{label}]({FILES_DIR}/{stored})") } else { format!("[{label}]({FILES_DIR}/{stored})") }
}


/// A file that opens as a document (and runs nothing, nor unpacks next to the notes' files).
pub fn is_document(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let documents = ["png", "jpg", "jpeg", "webp", "gif", "pdf", "txt", "md", "csv", "json", "xml", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "pages", "numbers", "key", "rtf", "mp3", "m4a", "wav", "mp4", "mov", "svg", "heic", "log", "sql"];
    documents.contains(&ext.as_str())
}


/// Opens a link of a note: a web address, or a document kept with the notes.
pub fn open_target(target: &str) {
    if target.starts_with("http://") || target.starts_with("https://") {
        return crate::terminal::links::open(target);
    }
    if let Some(path) = resolve(target).filter(|p| is_document(p)) {
        crate::terminal::links::open(&path.to_string_lossy());
    }
}


/// A note's title: its first line with text, without the "#" of a heading.
pub fn title_of(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|l| !l.is_empty()).map(|l| l.trim_start_matches('#').trim()).filter(|l| !l.is_empty())
}


/// The line after the title, without its Markdown marks.
pub fn preview_of(text: &str) -> Option<String> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("```"));
    lines.next()?;
    let line = lines.next()?;
    let line = line.trim_start_matches('#').trim_start_matches('>').trim_start();
    let (marker, _) = list_marker(line);
    Some(line[marker..].replace("**", "").replace('`', ""))
}


pub fn date_section(ms: i64, now: chrono::DateTime<chrono::Local>, t: &Strings) -> String {
    let day = local(ms).date_naive();
    let today = now.date_naive();
    let days = (today - day).num_days();
    if days <= 0 {
        t.notes_today.to_owned()
    } else if days == 1 {
        t.notes_yesterday.to_owned()
    } else if days < 7 {
        t.notes_week.to_owned()
    } else if days < 30 {
        t.notes_month.to_owned()
    } else if day.year() == today.year() {
        let month = t.months[day.month0() as usize];
        let mut chars = month.chars();
        chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
    } else {
        day.year().to_string()
    }
}


/// The time today, the date otherwise.
pub fn short_date(ms: i64, now: chrono::DateTime<chrono::Local>, t: &Strings) -> String {
    let d = local(ms);
    if d.date_naive() == now.date_naive() { d.format("%H:%M").to_string() } else { d.format(t.notes_date_format).to_string() }
}


pub fn long_date(ms: i64, t: &Strings) -> String {
    let d = local(ms);
    t.notes_long_date
        .replace("{day}", &d.day().to_string())
        .replace("{month}", t.months[d.month0() as usize])
        .replace("{year}", &d.year().to_string())
        .replace("{time}", &d.format("%H:%M").to_string())
}


/// The list mark starting `line` (already without its indent): its length, and for a task whether it
/// is ticked. "- ", "* ", "+ ", "1. ", "1) ", "- [ ] ", "- [x] ".
pub fn list_marker(line: &str) -> (usize, Option<bool>) {
    let b = line.as_bytes();
    if b.len() >= 2 && matches!(b[0], b'-' | b'*' | b'+') && b[1] == b' ' {
        if b.len() >= 5 && b[2] == b'[' && matches!(b[3], b' ' | b'x' | b'X') && b[4] == b']' && (b.len() == 5 || b[5] == b' ') {
            return (b.len().min(6), Some(b[3] != b' '));
        }
        return (2, None);
    }
    let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if (1..=3).contains(&digits) && b.len() >= digits + 2 && matches!(b[digits], b'.' | b')') && b[digits + 1] == b' ' {
        return (digits + 2, None);
    }
    (0, None)
}


/// "## " starting a line: the heading's level.
pub fn heading(line: &str) -> Option<usize> {
    let level = line.bytes().take_while(|c| *c == b'#').count();
    ((1..=6).contains(&level) && line.as_bytes().get(level) == Some(&b' ')).then_some(level)
}


pub fn byte_of(text: &str, chars: usize) -> usize {
    text.char_indices().nth(chars).map_or(text.len(), |(b, _)| b)
}


/// The line holding byte `at`: where it starts and ends (before its newline).
pub fn line_at(text: &str, at: usize) -> Range<usize> {
    let start = text[..at].rfind('\n').map_or(0, |p| p + 1);
    let end = text[at..].find('\n').map_or(text.len(), |p| at + p);
    start..end
}


/// Return pressed in a list: the next line starts the next item; pressed on an empty item, the list
/// ends there instead (as in macOS Notes). `cursor` is just after the new line. Returns where the
/// cursor goes when the text changed.
pub fn continue_list(text: &mut String, cursor: usize) -> Option<usize> {
    let byte = byte_of(text, cursor);
    if byte == 0 || text.as_bytes()[byte - 1] != b'\n' {
        return None;
    }
    let prev = line_at(text, byte - 1);
    let content = &text[prev.clone()];
    let indent = content.len() - content.trim_start().len();
    let item = &content[indent..];
    let (len, checked) = list_marker(item);
    if len == 0 {
        return None;
    }
    if item[len..].trim().is_empty() {
        text.replace_range(prev.start..byte, "");
        return Some(text[..prev.start].chars().count());
    }
    let marker = if checked.is_some() {
        format!("{} [ ] ", &item[..1])
    } else if let Ok(n) = item[..len - 2].parse::<u32>() {
        format!("{}{} ", n + 1, &item[len - 2..len - 1])
    } else {
        item[..len].to_owned()
    };
    let insert = format!("{}{marker}", &content[..indent]);
    let added = insert.chars().count();
    text.insert_str(byte, &insert);
    Some(cursor + added)
}


/// Puts `kind` at the start of the line of character `cursor`, or takes it away when it is there
/// (a heading goes #, ##, ###, then plain). Returns where the cursor goes.
pub fn toggle_prefix(text: &mut String, cursor: usize, kind: Prefix) -> usize {
    let byte = byte_of(text, cursor);
    let line = line_at(text, byte);
    let content = &text[line.clone()];
    let indent = content.len() - content.trim_start().len();
    let item = &content[indent..];
    let level = heading(item);
    let (list_len, checked) = list_marker(item);
    let numbered = list_len > 0 && item.as_bytes()[0].is_ascii_digit();
    let quote_len = if item.starts_with('>') { 1 + usize::from(item.as_bytes().get(1) == Some(&b' ')) } else { 0 };
    // The mark the line has, replaced by the new one.
    let any = level.map_or(if quote_len > 0 { quote_len } else { list_len }, |l| l + 1);
    let (old_len, new) = match kind {
        Prefix::Heading => match level {
            Some(l) if l >= 3 => (l + 1, String::new()),
            Some(l) => (l + 1, format!("{} ", "#".repeat(l + 1))),
            None => (any, "# ".to_owned()),
        },
        Prefix::Bullet if list_len > 0 && checked.is_none() && !numbered => (list_len, String::new()),
        Prefix::Bullet => (any, "- ".to_owned()),
        Prefix::Numbered if numbered => (list_len, String::new()),
        Prefix::Numbered => (any, "1. ".to_owned()),
        Prefix::Check if checked.is_some() => (list_len, String::new()),
        Prefix::Check => (any, "- [ ] ".to_owned()),
        Prefix::Quote if quote_len > 0 => (quote_len, String::new()),
        Prefix::Quote => (any, "> ".to_owned()),
    };
    let start = line.start + indent;
    let old_chars = text[start..start + old_len].chars().count();
    text.replace_range(start..start + old_len, &new);
    let line_chars = text[..start].chars().count();
    let new_chars = new.chars().count();
    if cursor >= line_chars + old_chars { cursor + new_chars - old_chars } else { line_chars + new_chars }
}
