//! A terminal pane under GPUI: the grid drawn cell by cell (each run of text placed at its column, so
//! wide characters and symbols never shift the rest), the keyboard (keys, the input method's
//! composed text, dead keys), the mouse (selection, links, wheel, programs reading the mouse) and the
//! clipboard.

use std::ops::Range;
use std::time::{Duration, Instant};

use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};
use ecolor::Color32;
use gpui::{
    Bounds, ClipboardItem, Context, CursorStyle, ElementInputHandler, EntityInputHandler, FocusHandle, Font, FontStyle, FontWeight, Hitbox, HitboxBehavior, Hsla, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollWheelEvent, ShapedLine, SharedString, StrikethroughStyle, TextRun, UTF16Selection, UnderlineStyle, Window, canvas, div, fill, font, point,
    prelude::*, px, size,
};

use super::colors::{hsla, with_alpha};
use super::{Look, keys};
use crate::terminal::{PADDING, Terminal};

/// The terminals' font, bundled (see `assets/fonts`).
pub use super::mono_font;

gpui::actions!(ronnie_text, [TextBigger, TextSmaller]);

/// The wheel turned this many lines with the text's key held: one point bigger or smaller.
const TEXT_NOTCH: f32 = 1.0;

/// One terminal shown in a pane.

pub struct TermPane {
    pub term: Terminal,
    pub focus: FocusHandle,
    /// Where the pointer last was over the grid, for a selection scrolling on while it stays still
    /// past an edge.
    drag_at: Option<([f32; 2], bool)>,
    last_drag: Instant,
    /// What the input method is composing (a dead key: `^` before the `e` of `ê`), drawn at the cursor.
    preedit: String,
    /// Files dropped on an SSH pane, to send to the server (taken by the shell).
    pub dropped: Vec<std::path::PathBuf>,
    /// The wheel turned with the text's key held, not yet a whole notch (a trackpad's small steps).
    text_wheel: f32,
    /// An SSH session not connected yet: a loader over the pane until the server says something.
    pub connecting: Option<Connecting>,
}

/// What the loader of an SSH session connecting says.
#[derive(Clone)]
pub struct Connecting {
    /// « Connexion à … ».
    pub title: String,
    /// `user@host:port`.
    pub address: String,
    /// Said once it lasts, with `{n}` its seconds.
    pub slow: &'static str,
    pub since: Instant,
}

/// The loader: a ring of dots turning (the brightest leading) around the server's icon, its name,
/// its address, and after a while how long it has waited.
fn connecting_layer(c: &Connecting, look: &Look, window: &mut Window) -> gpui::AnyElement {
    const DOTS: usize = 12;
    const RING: f32 = 30.;
    let g = &look.glass;
    let t = c.since.elapsed().as_secs_f32();
    let lead = t * 1.1 % 1.0;
    let mut ring = div().relative().size(px(RING * 2. + 12.)).flex().items_center().justify_center();
    for k in 0..DOTS {
        let at = k as f32 / DOTS as f32;
        let angle = at * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        // How far behind the leading dot, 0 (it) to 1.
        let behind = (lead - at).rem_euclid(1.0);
        let glow = (1.0 - behind).powf(2.2);
        let size = 4. + 4. * glow;
        let (x, y) = (RING + 6. + RING * angle.cos() - size / 2., RING + 6. + RING * angle.sin() - size / 2.);
        ring = ring.child(div().absolute().left(px(x)).top(px(y)).size(px(size)).rounded_full().bg(with_alpha_hsla(g.accent, 0.15 + 0.85 * glow)));
    }
    // The icon breathing in the middle.
    let breath = 0.75 + 0.25 * (t * 2.4).sin().abs();
    ring = ring.child(div().size(px(36.)).rounded_full().bg(with_alpha_hsla(g.accent, 0.16)).flex().items_center().justify_center().child(super::icons::icon("terminal", 17., with_alpha_hsla(g.accent, breath))));
    let waited = c.since.elapsed().as_secs();
    window.request_animation_frame();
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(with_alpha_hsla(g.pane, 0.55))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.))
                .child(ring)
                .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(g.text).child(c.title.clone()))
                .child(div().font_family(mono_font()).text_size(px(12.)).text_color(g.muted).child(c.address.clone()))
                .when(waited >= 6, |d| d.child(div().text_size(px(12.)).text_color(g.muted).child(c.slow.replace("{n}", &waited.to_string())))),
        )
        .into_any_element()
}

fn with_alpha_hsla(c: Hsla, a: f32) -> Hsla {
    Hsla { a: c.a * a, ..c }
}

impl TermPane {
    pub fn new(term: Terminal, cx: &mut Context<Self>) -> Self {
        Self { term, focus: cx.focus_handle(), drag_at: None, last_drag: Instant::now(), preedit: String::new(), dropped: Vec::new(), text_wheel: 0.0, connecting: None }
    }

    /// Cell size for the font size of the settings: the advance of "M", the row a little taller
    /// than the font (`line_height` × its size), both snapped to device pixels so rows never drift.
    pub fn cell_size(window: &Window, look: &Look) -> [f32; 2] {
        let scale = window.scale_factor();
        let id = window.text_system().resolve_font(&font(mono_font()));
        let w = window.text_system().advance(id, px(look.font_size), 'M').map(|s| f32::from(s.width)).unwrap_or(look.font_size * 0.6);
        let h = ((look.font_size * look.line_height) * scale).round() / scale;
        [w, h]
    }

    /// Pastes `text`; none: an image (or files, over SSH) is read by the program itself, files copied
    /// in the Finder have their paths typed here.
    pub fn paste(&mut self, text: Option<String>) {
        match text {
            Some(text) => self.term.paste_text(&text),
            None if self.term.remote => self.term.paste_image(),
            None => {
                let files = arboard::Clipboard::new().ok().and_then(|mut c| if c.get_image().is_ok() { None } else { c.get().file_list().ok() });
                let files: Vec<String> = files.unwrap_or_default().iter().filter(|p| p.is_file()).map(|p| {
                    let p = p.display().to_string();
                    if cfg!(windows) { crate::complete::completion_windows(&p, "", false) } else { crate::complete::completion(&p, "", false) }
                }).collect();
                if files.is_empty() {
                    self.term.paste_image();
                } else {
                    self.term.paste_text(&format!("{} ", files.join(" ")));
                }
            }
        }
    }

    /// Where the cursor's cell is, in the window, and the size of a cell.
    pub fn cursor_bounds(&self) -> (Point<Pixels>, [f32; 2]) {
        let (line, col) = {
            let term = self.term.term.lock();
            let p = term.grid().cursor.point;
            (p.line.0 + term.grid().display_offset() as i32, p.column.0)
        };
        let [x, y] = self.term.grid_origin;
        let [w, h] = self.term.cell;
        (point(px(x + col as f32 * w), px(y + line as f32 * h)), [w, h])
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let mac = cfg!(target_os = "macos");
        let plain = cx.global::<Look>().plain_clipboard;
        // Copy and paste: ⌘ C / ⌘ V on macOS; Ctrl+Shift+C / V elsewhere, or plain Ctrl+C with a
        // selection and Ctrl+V when the settings say so.
        let copy = if mac { m.platform && !m.control && k.key == "c" } else { m.control && k.key == "c" && (m.shift || (plain && self.term.has_selection())) };
        let paste = if mac { m.platform && !m.control && k.key == "v" } else { m.control && k.key == "v" && (m.shift || plain) };
        if copy {
            if let Some(text) = self.term.copy_text() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            // Plain Ctrl+C copied the selection: gone, the next one interrupts.
            if !mac && !m.shift {
                self.term.clear_selection();
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if paste {
            let text = cx.read_from_clipboard().and_then(|c| c.text());
            self.paste(text);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        // Claude Code: Shift+Enter goes to the line, as Alt+Enter does; shells keep it an Enter.
        if k.key == "enter" && m.shift && !m.alt && !m.platform && !m.control && self.term.runs_claude() {
            self.term.type_bytes(b"\x1b\r");
            cx.stop_propagation();
            return;
        }
        // Text with Shift or Option (and plain letters) comes through the input method instead.
        if let Some(bytes) = keys::key_to_bytes(k, self.term.mode()) {
            self.term.type_bytes(&bytes);
            cx.stop_propagation();
        }
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        let pos = [f32::from(ev.position.x), f32::from(ev.position.y)];
        match ev.button {
            MouseButton::Left => {
                if let Some(link) = self.term.link_at(pos, ev.modifiers.platform || ev.modifiers.control) {
                    let url = link.url.clone();
                    self.term.open_link(&url);
                } else {
                    self.term.pointer_press(pos, ev.click_count, ev.modifiers.shift);
                    self.last_drag = Instant::now();
                }
            }
            MouseButton::Middle => {
                let clipboard = cx.read_from_clipboard().and_then(|c| c.text());
                self.term.middle_click(clipboard);
            }
            _ => {}
        }
        cx.notify();
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let pos = [f32::from(ev.position.x), f32::from(ev.position.y)];
        if ev.pressed_button == Some(MouseButton::Left) {
            let dt = self.last_drag.elapsed().as_secs_f32();
            self.last_drag = Instant::now();
            let scrolling = self.term.pointer_drag(pos, dt, ev.modifiers.shift);
            self.keep_scrolling(pos, ev.modifiers.shift, scrolling, cx);
            cx.notify();
            return;
        }
        // Links underlined under the pointer (with ⌘ when the program reads the mouse).
        let link = self.term.link_at(pos, ev.modifiers.platform || ev.modifiers.control);
        let changed = link.as_ref().map(|l| &l.cells) != self.term.hover_link.as_ref().map(|l| &l.cells);
        self.term.hover_link = link;
        if changed {
            cx.notify();
        }
    }

    /// While a selection is dragged past the top or bottom edge, the view keeps scrolling even if
    /// the pointer stays still.
    fn keep_scrolling(&mut self, pos: [f32; 2], shift: bool, scrolling: bool, cx: &mut Context<Self>) {
        let was = self.drag_at.is_some();
        self.drag_at = scrolling.then_some((pos, shift));
        if scrolling && !was {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(16)).await;
                    let go = this.update(cx, |this, cx| {
                        let Some((pos, shift)) = this.drag_at else { return false };
                        let dt = this.last_drag.elapsed().as_secs_f32();
                        this.last_drag = Instant::now();
                        let more = this.term.pointer_drag(pos, dt, shift);
                        if !more {
                            this.drag_at = None;
                        }
                        cx.notify();
                        more
                    });
                    if !matches!(go, Ok(true)) {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    fn on_mouse_up(&mut self, ev: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if ev.button == MouseButton::Left {
            self.drag_at = None;
            let pos = [f32::from(ev.position.x), f32::from(ev.position.y)];
            self.term.pointer_release(pos, ev.modifiers.shift);
            cx.notify();
        }
    }

    fn on_scroll(&mut self, ev: &ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        let lines = match ev.delta {
            ScrollDelta::Pixels(p) => f32::from(p.y) / self.term.cell[1],
            ScrollDelta::Lines(l) => l.y,
        };
        // The key of the settings held (Settings › Shortcuts): the terminals' text bigger or smaller.
        let m = &ev.modifiers;
        let command = if cfg!(target_os = "macos") { m.platform } else { m.control };
        if cx.global::<Look>().text_wheels.iter().any(|w| w.held(command, m.control, m.alt, m.shift)) {
            self.text_wheel += lines;
            while self.text_wheel.abs() >= TEXT_NOTCH {
                let up = self.text_wheel > 0.0;
                self.text_wheel -= TEXT_NOTCH.copysign(self.text_wheel);
                if up {
                    window.dispatch_action(Box::new(TextBigger), cx);
                } else {
                    window.dispatch_action(Box::new(TextSmaller), cx);
                }
            }
            return;
        }
        self.text_wheel = 0.0;
        let pos = [f32::from(ev.position.x), f32::from(ev.position.y)];
        self.term.wheel(lines, pos, ev.modifiers.shift);
        cx.notify();
    }
}

/// What a frame of the grid paints, worked out before painting.
struct Frame {
    backgrounds: Vec<(Bounds<Pixels>, Hsla)>,
    /// Each run of text at its place.
    texts: Vec<(Point<Pixels>, ShapedLine)>,
    /// Lines over the text: a non-block cursor, link underlines, the input method's text.
    overlays: Vec<(Bounds<Pixels>, Hsla)>,
    cursor_outline: Option<(Bounds<Pixels>, Hsla)>,
    preedit: Option<(Point<Pixels>, ShapedLine)>,
    /// Box drawing and Powerline characters, drawn as shapes (see `terminal::boxdraw`).
    marks: Vec<(crate::terminal::boxdraw::Mark, Hsla)>,
    hitbox: Hitbox,
    link: bool,
    line_height: Pixels,
}

/// Characters guaranteed to be in the main font with the cell's exact advance: they can share a run.
fn is_grid_safe(c: char) -> bool {
    c.is_ascii() || ('\u{a0}'..='\u{24f}').contains(&c) || ('\u{2500}'..='\u{259f}').contains(&c)
}

#[derive(Clone, PartialEq)]
struct Style {
    fg: Hsla,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

fn mono(bold: bool, italic: bool) -> Font {
    let mut f = font(mono_font());
    if bold {
        f.weight = FontWeight::BOLD;
    }
    if italic {
        f.style = FontStyle::Italic;
    }
    f
}

fn run_of(len: usize, s: &Style) -> TextRun {
    TextRun {
        len,
        font: mono(s.bold, s.italic),
        color: s.fg,
        background_color: None,
        underline: s.underline.then(|| UnderlineStyle { thickness: px(1.0), color: Some(s.fg), wavy: false }),
        strikethrough: s.strike.then(|| StrikethroughStyle { thickness: px(1.0), color: Some(s.fg) }),
    }
}

/// A row's text being gathered: runs of grid-safe characters, cut at the others.
struct Segment {
    col: usize,
    text: String,
    runs: Vec<TextRun>,
    style: Option<Style>,
}

impl Segment {
    fn new(col: usize) -> Self {
        Self { col, text: String::new(), runs: Vec::new(), style: None }
    }

    fn push(&mut self, c: char, style: &Style) {
        let start = self.text.len();
        self.text.push(c);
        let len = self.text.len() - start;
        match (self.style.as_ref(), self.runs.last_mut()) {
            (Some(s), Some(run)) if s == style => run.len += len,
            _ => {
                self.runs.push(run_of(len, style));
                self.style = Some(style.clone());
            }
        }
    }
}

impl Render for TermPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = cx.global::<Look>().clone();
        let cell = Self::cell_size(window, &look);
        let focused = self.focus.is_focused(window);
        if !focused {
            self.preedit.clear();
        }
        let theme = look.theme.clone();
        {
            let mut copy = |text: String| cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.term.set_allow_clipboard(look.clipboard_from_programs);
            self.term.process_events(&theme, &mut copy);
        }
        self.term.refresh_find();
        let entity = cx.entity();
        let preedit = self.preedit.clone();
        let link_hover = self.term.hover_link.is_some();
        // Connected (or gone): the loader goes for good.
        if self.connecting.is_some() && (self.term.has_output() || self.term.has_exited()) {
            self.connecting = None;
        }
        let loader = self.connecting.as_ref().map(|c| connecting_layer(c, &look, window));
        // The Christmas theme's winter scene, behind the text.
        let winter = look.theme.christmas.then(|| super::winter::scene(look.christmas_motion));
        // The Stranger Things theme's wall of letters, behind the text.
        let upside = look.theme.stranger.then(super::upside::scene);

        div()
            .id(("term", self.term.id))
            .relative()
            .track_focus(&self.focus)
            .size_full()
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_scroll_wheel(cx.listener(Self::on_scroll))
            // Files dragged from the Finder: their paths typed at the cursor, escaped, as other
            // terminals do (Claude Code attaches the images).
            .drag_over::<gpui::ExternalPaths>(|style, _, _, cx| style.border_2().border_color(cx.global::<Look>().glass.accent))
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, window, cx| {
                // A server can't open them: sent to it, then their paths typed (see shell/upload.rs).
                if this.term.remote {
                    this.dropped.extend(paths.paths().iter().filter(|p| p.is_file()).cloned());
                    window.focus(&this.focus);
                    cx.notify();
                    return;
                }
                let escaped: Vec<String> = paths
                    .paths()
                    .iter()
                    .map(|p| {
                        let p = p.display().to_string();
                        if cfg!(windows) { crate::complete::completion_windows(&p, "", false) } else { crate::complete::completion(&p, "", false) }
                    })
                    .collect();
                if !escaped.is_empty() {
                    this.term.paste_text(&format!("{} ", escaped.join(" ")));
                    window.focus(&this.focus);
                    cx.notify();
                }
            }))
            .children(winter)
            .children(upside)
            .child(
                canvas(
                    {
                        let entity = entity.clone();
                        move |bounds, window, cx| {
                            let grid = bounds.inset(px(PADDING));
                            entity.update(cx, |pane, _| {
                                pane.term.resize_grid(f32::from(grid.size.width), f32::from(grid.size.height), cell);
                                pane.term.set_grid_origin([f32::from(grid.origin.x), f32::from(grid.origin.y)]);
                            });
                            // A command failed in sight: the pane flashes, fading out.
                            let flash = entity.update(cx, |pane, _| pane.term.flash_level());
                            if flash.is_some() {
                                window.request_animation_frame();
                            }
                            let pane = entity.read(cx);
                            (prepare(&pane.term, grid, cell, &look, focused, &preedit, link_hover, window), flash)
                        }
                    },
                    move |bounds, (frame, flash): (Frame, Option<(ecolor::Color32, f32)>), window, cx| {
                        let focus = entity.read(cx).focus.clone();
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                        window.set_cursor_style(if frame.link { CursorStyle::PointingHand } else { CursorStyle::IBeam }, &frame.hitbox);
                        for (b, c) in &frame.backgrounds {
                            window.paint_quad(fill(*b, *c));
                        }
                        for (origin, line) in &frame.texts {
                            let _ = line.paint(*origin, frame.line_height, window, cx);
                        }
                        for (mark, color) in &frame.marks {
                            paint_mark(mark, *color, window);
                        }
                        for (b, c) in &frame.overlays {
                            window.paint_quad(fill(*b, *c));
                        }
                        if let Some((b, c)) = frame.cursor_outline {
                            window.paint_quad(gpui::outline(b, c, gpui::BorderStyle::Solid));
                        }
                        if let Some((origin, line)) = &frame.preedit {
                            let _ = line.paint(*origin, frame.line_height, window, cx);
                        }
                        if let Some((color, k)) = flash {
                            window.paint_quad(fill(bounds, crate::ui::colors::with_alpha(color, 0.22 * k)));
                        }
                    },
                )
                .size_full(),
            )
            .children(loader)
    }
}

/// A few characters of a terminal, of one color.
pub struct Bit {
    pub row: usize,
    pub col: usize,
    pub text: String,
    pub color: Hsla,
    pub bold: bool,
}

/// The last `rows` rows written on a terminal's screen, cut at `cols` columns: for a small view of it.
pub fn last_rows(t: &Terminal, theme: &crate::theme::Theme, rows: usize, cols: usize) -> Vec<Bit> {
    let term = t.term.lock();
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let colors = content.colors;
    let mut bits: Vec<Bit> = Vec::new();
    for indexed in content.display_iter {
        let (row, col, c) = ((indexed.point.line.0 + offset) as usize, indexed.point.column.0, indexed.cell.c);
        let flags = indexed.cell.flags;
        if col >= cols || matches!(c, ' ' | '\0' | '\t') || flags.intersects(Flags::HIDDEN | Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let from = if flags.contains(Flags::INVERSE) { indexed.cell.bg } else { indexed.cell.fg };
        let mut color = theme.resolve(from, colors);
        if flags.contains(Flags::INVERSE) {
            color = theme.fg;
        }
        if flags.contains(Flags::DIM) {
            color = color.gamma_multiply(0.66);
        }
        let (color, bold) = (hsla(color), flags.contains(Flags::BOLD));
        match bits.last_mut() {
            // One space between two words of a color: a single piece.
            Some(b) if b.row == row && b.color == color && b.bold == bold && col - (b.col + b.text.chars().count()) <= 1 => {
                if col > b.col + b.text.chars().count() {
                    b.text.push(' ');
                }
                b.text.push(c);
            }
            _ => bits.push(Bit { row, col, text: c.to_string(), color, bold }),
        }
    }
    let first = bits.last().map_or(0, |b| (b.row + 1).saturating_sub(rows));
    bits.retain(|b| b.row >= first);
    bits.iter_mut().for_each(|b| b.row -= first);
    bits
}

/// Works out what the grid shows: backgrounds, runs of text, selection, cursor, the search's
/// occurrences, the link under the pointer.
#[allow(clippy::too_many_arguments)]
fn prepare(t: &Terminal, grid: Bounds<Pixels>, cell: [f32; 2], look: &Look, focused: bool, preedit: &str, link_hover: bool, window: &mut Window) -> Frame {
    let theme = &look.theme;
    let font_size = px(look.font_size);
    let line_height = px(cell[1]);
    let (ox, oy) = (f32::from(grid.origin.x), f32::from(grid.origin.y));
    let cell_bounds = |row: usize, col: usize, width: usize| Bounds { origin: point(px(ox + col as f32 * cell[0]), px(oy + row as f32 * cell[1])), size: size(px(cell[0] * width as f32), px(cell[1])) };
    let hitbox = window.insert_hitbox(grid.dilate(px(PADDING)), HitboxBehavior::Normal);
    let ppp = window.scale_factor();
    let mut marks = Vec::new();

    let term = t.term.lock();
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let colors = content.colors;
    let cursor = content.cursor;
    let default_bg = theme.resolve(Color::Named(NamedColor::Background), colors);
    let show_cursor = content.mode.contains(TermMode::SHOW_CURSOR) && cursor.shape != CursorShape::Hidden;
    let block_cursor = show_cursor && focused && cursor.shape == CursorShape::Block;
    let cursor_color = theme.resolve(Color::Named(NamedColor::Cursor), colors);
    let selection = content.selection;

    let mut backgrounds: Vec<(Bounds<Pixels>, Hsla)> = Vec::new();
    let mut bg_run: Option<(usize, usize, usize, Color32)> = None;
    let mut texts = Vec::new();
    let mut segment = Segment::new(0);
    let mut row_cur = usize::MAX;
    let shape = |seg: &mut Segment, row: usize, window: &mut Window, texts: &mut Vec<(Point<Pixels>, ShapedLine)>| {
        if !seg.text.trim().is_empty() {
            let text: SharedString = std::mem::take(&mut seg.text).into();
            let line = window.text_system().shape_line(text, font_size, &seg.runs, None);
            texts.push((point(px(ox + seg.col as f32 * cell[0]), px(oy + row as f32 * cell[1])), line));
        }
    };
    let flush_bg = |run: &mut Option<(usize, usize, usize, Color32)>, backgrounds: &mut Vec<(Bounds<Pixels>, Hsla)>| {
        if let Some((r, s, e, c)) = run.take() {
            backgrounds.push((cell_bounds(r, s, e - s), hsla(c)));
        }
    };

    for indexed in content.display_iter {
        let row = (indexed.point.line.0 + offset) as usize;
        let col = indexed.point.column.0;
        let flags = indexed.cell.flags;
        if row != row_cur {
            if row_cur != usize::MAX {
                shape(&mut segment, row_cur, window, &mut texts);
            }
            flush_bg(&mut bg_run, &mut backgrounds);
            row_cur = row;
            segment = Segment::new(0);
        }

        let mut fg_color = indexed.cell.fg;
        if flags.contains(Flags::BOLD)
            && let Color::Named(n) = fg_color
            && (n as usize) < 8
        {
            fg_color = Color::Indexed(n as u8 + 8);
        }
        let mut fg = theme.resolve(fg_color, colors);
        let mut bg = theme.resolve(indexed.cell.bg, colors);
        if flags.contains(Flags::DIM) {
            fg = fg.gamma_multiply(0.66);
        }
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if selection.is_some_and(|s| s.contains(indexed.point)) {
            bg = theme.selection;
        }
        if block_cursor && indexed.point == cursor.point {
            bg = cursor_color;
            fg = theme.bg;
        }

        let width = if flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
        if flags.contains(Flags::WIDE_CHAR_SPACER) {
            // Covered by the wide character before it.
        } else if bg != default_bg {
            match &mut bg_run {
                Some((_, _, end, c)) if *end == col && *c == bg => *end = col + width,
                _ => {
                    flush_bg(&mut bg_run, &mut backgrounds);
                    bg_run = Some((row, col, col + width, bg));
                }
            }
        } else {
            flush_bg(&mut bg_run, &mut backgrounds);
        }

        if flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let style = Style { fg: hsla(fg), bold: flags.contains(Flags::BOLD), italic: flags.contains(Flags::ITALIC), underline: flags.intersects(Flags::ALL_UNDERLINES), strike: flags.contains(Flags::STRIKEOUT) };
        // A tab leaves '\t' in the first cell it skips (kept for copying): drawn as a blank, or the font's width for it shifts the rest of the line.
        let c = if flags.contains(Flags::HIDDEN) || matches!(indexed.cell.c, '\0' | '\t') { ' ' } else { indexed.cell.c };
        let r = cell_bounds(row, col, width);
        let rect = crate::terminal::boxdraw::Rect::new([f32::from(r.origin.x), f32::from(r.origin.y)], [f32::from(r.origin.x + r.size.width), f32::from(r.origin.y + r.size.height)]);
        if let Some(found) = (!c.is_ascii()).then(|| crate::terminal::boxdraw::marks(c, rect, ppp)).flatten() {
            shape(&mut segment, row, window, &mut texts);
            segment = Segment::new(col + width);
            marks.extend(found.into_iter().map(|m| (m, style.fg)));
        } else if width == 1 && is_grid_safe(c) && indexed.cell.zerowidth().is_none() {
            if segment.text.is_empty() {
                segment.col = col;
            }
            segment.push(c, &style);
        } else {
            // On its own, at its column: whatever its width in the font, the rest stays in place.
            shape(&mut segment, row, window, &mut texts);
            segment = Segment::new(col + width);
            let mut alone = Segment::new(col);
            alone.push(c, &style);
            if let Some(extra) = indexed.cell.zerowidth() {
                for z in extra {
                    alone.text.push(*z);
                    if let Some(run) = alone.runs.last_mut() {
                        run.len += z.len_utf8();
                    }
                }
            }
            shape(&mut alone, row, window, &mut texts);
        }
    }
    if row_cur != usize::MAX {
        shape(&mut segment, row_cur, window, &mut texts);
    }
    flush_bg(&mut bg_run, &mut backgrounds);

    let mut overlays = Vec::new();
    let mut cursor_outline = None;
    let cursor_row = cursor.point.line.0 + offset;
    if show_cursor && !block_cursor && cursor_row >= 0 {
        let r = cell_bounds(cursor_row as usize, cursor.point.column.0, 1);
        match cursor.shape {
            CursorShape::Beam => overlays.push((Bounds { origin: r.origin, size: size(px(2.0), r.size.height) }, hsla(cursor_color))),
            CursorShape::Underline => overlays.push((Bounds { origin: point(r.origin.x, r.origin.y + r.size.height - px(2.0)), size: size(r.size.width, px(2.0)) }, hsla(cursor_color))),
            _ => cursor_outline = Some((r, hsla(cursor_color))),
        }
    }
    // The link under the pointer, underlined.
    if let Some(link) = &t.hover_link {
        for p in &link.cells {
            let row = p.line.0 + offset;
            if row < 0 || row >= t.size.rows as i32 {
                continue;
            }
            let r = cell_bounds(row as usize, p.column.0, 1);
            overlays.push((Bounds { origin: point(r.origin.x, r.origin.y + r.size.height - px(2.0)), size: size(r.size.width, px(1.0)) }, hsla(theme.accent)));
        }
    }
    // Text search: every occurrence on screen, the current one stronger.
    if let Some(find) = &t.find {
        for (i, cells) in find.matches.iter().enumerate() {
            let color = if i == find.current { with_alpha(theme.accent, 0.45) } else { with_alpha(theme.ansi[3], 0.25) };
            for p in cells {
                let row = p.line.0 + offset;
                if row < 0 || row >= t.size.rows as i32 {
                    continue;
                }
                overlays.push((cell_bounds(row as usize, p.column.0, 1), color));
            }
        }
    }
    // What the input method composes, over the cursor.
    let preedit = (!preedit.is_empty() && cursor_row >= 0).then(|| {
        let r = cell_bounds(cursor_row as usize, cursor.point.column.0, preedit.chars().count());
        overlays.push((r, hsla(theme.bg)));
        overlays.push((Bounds { origin: point(r.origin.x, r.origin.y + r.size.height - px(1.0)), size: size(r.size.width, px(1.0)) }, hsla(theme.accent)));
        let style = Style { fg: hsla(theme.accent), bold: false, italic: false, underline: false, strike: false };
        let line = window.text_system().shape_line(SharedString::from(preedit.to_owned()), font_size, &[run_of(preedit.len(), &style)], None);
        (r.origin, line)
    });
    drop(term);
    Frame { backgrounds, texts, overlays, cursor_outline, preedit, marks, hitbox, link: link_hover, line_height }
}

impl EntityInputHandler for TermPane {
    fn text_for_range(&mut self, _: Range<usize>, _: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        None
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.preedit.is_empty()).then(|| 0..self.preedit.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.preedit.clear();
        cx.notify();
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.preedit.clear();
        self.term.type_bytes(text.as_bytes());
        cx.notify();
    }

    fn replace_and_mark_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        self.preedit = text.to_owned();
        cx.notify();
    }

    fn bounds_for_range(&mut self, _: Range<usize>, _: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        // The input method's window goes under the cursor.
        let (line, col) = {
            let term = self.term.term.lock();
            let p = term.grid().cursor.point;
            (p.line.0 + term.grid().display_offset() as i32, p.column.0)
        };
        let [x, y] = self.term.grid_origin;
        let [w, h] = self.term.cell;
        Some(Bounds { origin: point(px(x + col as f32 * w), px(y + line as f32 * h)), size: size(px(w), px(h)) })
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}


/// A box drawing or Powerline shape, in the character's color.
fn paint_mark(mark: &crate::terminal::boxdraw::Mark, color: Hsla, window: &mut Window) {
    use crate::terminal::boxdraw::Mark;
    let pos = |p: &[f32; 2]| point(px(p[0]), px(p[1]));
    match mark {
        Mark::Fill(r, alpha) => window.paint_quad(fill(Bounds::from_corners(pos(&r.min), pos(&r.max)), Hsla { a: color.a * alpha, ..color })),
        Mark::Polygon(points) | Mark::Line(points) => {
            let mut path = if matches!(mark, Mark::Line(_)) { gpui::PathBuilder::stroke(px(1.0)) } else { gpui::PathBuilder::fill() };
            let mut points = points.iter();
            let Some(first) = points.next() else { return };
            path.move_to(pos(first));
            for p in points {
                path.line_to(pos(p));
            }
            if matches!(mark, Mark::Polygon(_)) {
                path.close();
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        }
    }
}
