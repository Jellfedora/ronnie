//! A terminal (see `crate::terminal`) shown by egui: drawn in its pane, given the keyboard and the
//! mouse (selection, links, wheel, programs reading the mouse themselves), the input method.

mod boxdraw;
mod input;
mod render;

pub use render::FontSet;

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use egui::{Event, EventFilter, Id, Key, MouseWheelUnit, PointerButton, Pos2, Rect, Response, Sense, Ui, Vec2};

use crate::terminal::{GridSize, PADDING, Terminal, links};
use crate::theme::Theme;

impl Terminal {
    /// egui's id for this terminal (its keyboard focus).
    fn egui_id(&self) -> Id {
        Id::new(("terminal", self.id))
    }

    /// Size of a character cell on screen, as drawn last frame.
    pub fn cell_size(&self) -> Vec2 {
        Vec2::from(self.cell)
    }

    /// Screen position just right of the cursor, as drawn last frame.
    pub fn cursor_pos(&self) -> Pos2 {
        let cursor = self.term.lock().grid().cursor.point;
        Pos2::from(self.grid_origin) + Vec2::new(cursor.column.0 as f32 * self.cell[0], cursor.line.0 as f32 * self.cell[1])
    }

    pub fn request_focus(&self, ui: &Ui) {
        ui.memory_mut(|m| m.request_focus(self.egui_id()));
    }

    /// The keyboard goes to this terminal.
    pub fn has_focus(&self, ui: &Ui) -> bool {
        ui.memory(|m| m.has_focus(self.egui_id()))
    }

    fn resize_to(&mut self, area: Rect, cell: Vec2) {
        let cols = ((area.width() / cell.x).floor() as usize).max(2);
        let rows = ((area.height() / cell.y).floor() as usize).max(1);
        if cols == self.size.cols && rows == self.size.rows && [cell.x, cell.y] == self.cell {
            return;
        }
        self.size = GridSize { cols, rows };
        self.cell = [cell.x, cell.y];
        self.term.lock().resize(self.size);
        self.backend.resize(cols as u16, rows as u16, cell.x as u16, cell.y as u16);
    }

    /// Grid point under a screen position, plus which half of the cell it falls in.
    fn point_at(&self, grid_origin: Pos2, pos: Pos2, display_offset: usize) -> (Point, Side) {
        let rel = pos - grid_origin;
        let col_f = (rel.x / self.cell[0]).max(0.0);
        let col = (col_f as usize).min(self.size.cols - 1);
        let row = ((rel.y / self.cell[1]).max(0.0) as usize).min(self.size.rows - 1);
        let side = if col_f.fract() > 0.5 { Side::Right } else { Side::Left };
        (Point::new(Line(row as i32 - display_offset as i32), Column(col)), side)
    }

    /// Draws the terminal in `rect` and handles its keyboard and mouse input.
    pub fn ui(&mut self, ui: &mut Ui, rect: Rect, theme: &Theme, fonts: &FontSet) -> Response {
        let ctx = ui.ctx().clone();
        self.process_events(theme, &mut |text| ctx.copy_text(text));
        self.refresh_find();
        let cell = fonts.cell_size(ui);
        let grid_rect = rect.shrink(PADDING);
        self.resize_to(grid_rect, cell);

        let response = ui.interact(rect, self.egui_id(), Sense::click_and_drag());
        if response.clicked() || response.drag_started() {
            response.request_focus();
        }
        let focused = response.has_focus();
        if focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    self.egui_id(),
                    EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                )
            });
            self.handle_keyboard(ui);
        }
        self.hover_link = self.link_under_pointer(ui, &response, grid_rect.min);
        self.handle_mouse(ui, &response, grid_rect.min);
        // An OSC 8 link's visible text may hide its target: show the real one.
        let response = match self.hover_link.as_ref().filter(|l| l.osc8) {
            Some(link) => response.on_hover_text(&link.url),
            None => response,
        };

        if response.hovered() {
            let icon = if self.hover_link.is_some() { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Text };
            ui.ctx().set_cursor_icon(icon);
        }

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme.bg);
        let term = self.term.lock();
        render::paint(&painter, grid_rect.min, cell, &term, theme, fonts, focused);
        self.grid_origin = [grid_rect.min.x, grid_rect.min.y];
        // macOS: the input method on while the pane has the focus, or dead keys (^, ¨, ~…) are lost and
        // `^` then `e` types a bare `e`. Its pending key is drawn over the cursor until the next one.
        if !focused {
            self.preedit.clear();
        } else if cfg!(target_os = "macos") {
            let point = term.grid().cursor.point;
            let row = point.line.0 + term.grid().display_offset() as i32;
            let at = grid_rect.min + Vec2::new(point.column.0 as f32 * cell.x, row as f32 * cell.y);
            let cursor_rect = Rect::from_min_size(at, Vec2::new(1.0, cell.y));
            ui.ctx().output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    purpose: egui::IMEPurpose::Terminal,
                    rect: grid_rect,
                    cursor_rect,
                    should_interrupt_composition: false,
                })
            });
            if !self.preedit.is_empty() {
                let w = cell.x * self.preedit.chars().count() as f32;
                let r = Rect::from_min_size(at, Vec2::new(w, cell.y));
                painter.rect_filled(r, 0.0, theme.bg);
                painter.text(
                    at,
                    egui::Align2::LEFT_TOP,
                    &self.preedit,
                    egui::FontId::new(fonts.size, egui::FontFamily::Name("mono".into())),
                    theme.accent,
                );
                painter.hline(r.x_range(), r.max.y - 1.0, egui::Stroke::new(1.0, theme.accent));
            }
        }
        if let Some(link) = &self.hover_link {
            let offset = term.grid().display_offset() as i32;
            for p in &link.cells {
                let row = p.line.0 + offset;
                if row < 0 || row >= self.size.rows as i32 {
                    continue;
                }
                let x = grid_rect.min.x + p.column.0 as f32 * cell.x;
                let y = grid_rect.min.y + (row + 1) as f32 * cell.y - 2.0;
                painter.hline(x..=x + cell.x, y, egui::Stroke::new(1.0, theme.accent));
            }
        }
        // Text search: every occurrence on screen, the current one stronger.
        if let Some(find) = &self.find {
            let offset = term.grid().display_offset() as i32;
            for (i, cells) in find.matches.iter().enumerate() {
                let color = if i == find.current {
                    theme.accent.gamma_multiply(0.55)
                } else {
                    theme.ansi[3].gamma_multiply(0.28)
                };
                for p in cells {
                    let row = p.line.0 + offset;
                    if row < 0 || row >= self.size.rows as i32 {
                        continue;
                    }
                    let min = grid_rect.min + Vec2::new(p.column.0 as f32 * cell.x, row as f32 * cell.y);
                    painter.rect_filled(Rect::from_min_size(min, cell), 0.0, color);
                }
            }
        }
        drop(term);
        response
    }

    fn handle_keyboard(&mut self, ui: &Ui) {
        let (events, mods) = ui.input(|i| (i.events.clone(), i.modifiers));
        let mode = *self.term.lock().mode();
        let mac = cfg!(target_os = "macos");

        for event in events {
            match event {
                Event::Text(text) => {
                    // On Linux/Windows, Alt+key is sent as ESC-prefixed through the key event.
                    if !(mods.alt && !mac) {
                        self.write_user(text.as_bytes());
                    }
                }
                Event::Ime(egui::ImeEvent::Commit(text)) => {
                    self.preedit.clear();
                    self.write_user(text.as_bytes());
                }
                Event::Ime(egui::ImeEvent::Preedit { text, .. }) => self.preedit = text,
                // An image on the clipboard: the paste shortcut is passed on for Claude Code to read it.
                Event::Key { key: Key::V, pressed: false, .. } => {
                    if !std::mem::take(&mut self.v_press_seen) {
                        // Over SSH, files copied (Explorer) count too: no text, so the paste was swallowed.
                        let wanted = arboard::Clipboard::new().is_ok_and(|mut c| c.get_image().is_ok() || (self.remote && c.get_text().is_err() && c.get().file_list().is_ok_and(|f| !f.is_empty())));
                        if wanted {
                            self.paste_image();
                        }
                    }
                }
                Event::Key { key, pressed: true, modifiers, .. } => {
                    self.v_press_seen |= key == Key::V;
                    // Claude Code: Shift+Enter goes to the line, as Alt+Enter does (what its /terminal-setup
                    // sets up in other terminals); shells keep it an Enter.
                    let claude = self.activity.program.as_deref().is_some_and(crate::claude::is_claude);
                    if key == Key::Enter && modifiers.shift && !modifiers.alt && !modifiers.command && claude {
                        self.write_user(b"\x1b\r");
                    } else if let Some(bytes) = input::key_to_bytes(key, modifiers, mode) {
                        self.write_user(&bytes);
                    }
                }
                // Outside macOS, Ctrl+C/X/V arrive as clipboard events: only Ctrl+Shift means clipboard,
                // unless plain Ctrl+C copies a selection (then gone, the next one interrupts).
                Event::Copy => {
                    let selected = self.plain_clipboard && self.has_selection();
                    if mac || mods.shift || selected {
                        if let Some(text) = self.selection_text() {
                            ui.ctx().copy_text(text);
                        }
                        if selected && !mods.shift {
                            self.term.lock().selection = None;
                            self.program_copy = None;
                        }
                    } else {
                        self.write_user(b"\x03");
                    }
                }
                Event::Cut if !mac => self.write_user(b"\x18"),
                Event::Paste(text) => {
                    self.v_press_seen = true;
                    if mac || mods.shift || self.plain_clipboard {
                        self.paste(&text, mode);
                    } else {
                        self.write_user(b"\x16");
                    }
                }
                _ => {}
            }
        }
    }

    /// Links are clickable unless the program handles the mouse itself; Cmd (Ctrl) makes them clickable anyway.
    fn link_under_pointer(&self, ui: &Ui, response: &Response, grid_origin: Pos2) -> Option<links::Link> {
        if !response.hovered() {
            return None;
        }
        let (pos, command) = ui.input(|i| (i.pointer.hover_pos(), i.modifiers.command));
        let term = self.term.lock();
        if term.mode().intersects(TermMode::MOUSE_MODE) && !command {
            return None;
        }
        let (point, _) = self.point_at(grid_origin, pos?, term.grid().display_offset());
        links::link_at(&term, point)
    }

    fn handle_mouse(&mut self, ui: &Ui, response: &Response, grid_origin: Pos2) {
        if response.clicked_by(PointerButton::Primary) {
            if let Some(link) = &self.hover_link {
                // Web links open right away; anything else waits for the user's confirmation.
                if links::is_safe(&link.url) {
                    links::open(&link.url);
                } else {
                    self.link_request = Some(link.url.clone());
                }
                return;
            }
        }
        let (mode, offset) = {
            let term = self.term.lock();
            (*term.mode(), term.grid().display_offset())
        };
        let shift = ui.input(|i| i.modifiers.shift);
        let report = mode.intersects(TermMode::MOUSE_MODE) && !shift;
        let pos = ui.input(|i| i.pointer.interact_pos());

        // Wheel.
        if response.hovered() {
            let events = ui.input(|i| i.events.clone());
            for event in events {
                if let Event::MouseWheel { unit, delta, .. } = event {
                    self.scroll_acc += match unit {
                        MouseWheelUnit::Point => delta.y / self.cell[1],
                        MouseWheelUnit::Line => delta.y,
                        MouseWheelUnit::Page => delta.y * self.size.rows as f32,
                    };
                }
            }
            let lines = self.scroll_acc.trunc() as i32;
            if lines != 0 {
                self.scroll_acc -= lines as f32;
                if report {
                    if let Some(p) = pos {
                        let (point, _) = self.point_at(grid_origin, p, 0);
                        let button = if lines > 0 { 64 } else { 65 };
                        for _ in 0..lines.abs() {
                            self.report_mouse(mode, button, point, true);
                        }
                    }
                } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
                    let seq = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
                        (true, true) => "\x1bOA",
                        (true, false) => "\x1b[A",
                        (false, true) => "\x1bOB",
                        (false, false) => "\x1b[B",
                    };
                    self.write(seq.repeat(lines.unsigned_abs() as usize).as_bytes());
                } else {
                    self.term.lock().scroll_display(Scroll::Delta(lines));
                }
            }
        }

        let Some(pos) = pos else { return };

        if report {
            let (point, _) = self.point_at(grid_origin, pos, 0);
            let pressed = ui.input(|i| i.pointer.button_pressed(PointerButton::Primary));
            let released = ui.input(|i| i.pointer.button_released(PointerButton::Primary));
            if response.hovered() && pressed {
                // The program's selection goes away (a new one comes with its own copy).
                self.program_copy = None;
                self.mouse_down = true;
                self.report_mouse(mode, 0, point, true);
            } else if self.mouse_down && released {
                self.mouse_down = false;
                self.report_mouse(mode, 0, point, false);
            } else if self.mouse_down && response.dragged() && mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) {
                self.report_mouse(mode, 32, point, true);
            }
            return;
        }

        // Selection.
        let (point, side) = self.point_at(grid_origin, pos, offset);
        if response.double_clicked() || response.triple_clicked() {
            let ty = if response.triple_clicked() { SelectionType::Lines } else { SelectionType::Semantic };
            self.term.lock().selection = Some(Selection::new(ty, point, side));
        } else if response.drag_started_by(PointerButton::Primary) {
            self.drag_scroll = 0.0;
            self.term.lock().selection = Some(Selection::new(SelectionType::Simple, point, side));
        } else if response.dragged_by(PointerButton::Primary) {
            // Near the top or bottom edge (or past it): the view scrolls, faster the closer or further.
            let edge = self.cell[1] * 1.5;
            let (top, bottom) = (grid_origin.y + edge, grid_origin.y + self.size.rows as f32 * self.cell[1] - edge);
            let past = if pos.y < top {
                (top - pos.y) / self.cell[1]
            } else if pos.y > bottom {
                (bottom - pos.y) / self.cell[1]
            } else {
                0.0
            };
            let mut term = self.term.lock();
            if past != 0.0 {
                let dt = ui.input(|i| i.stable_dt).min(0.1);
                self.drag_scroll += past.signum() * (6.0 + past.abs() * 10.0).min(120.0) * dt;
                let lines = self.drag_scroll.trunc() as i32;
                if lines != 0 {
                    self.drag_scroll -= lines as f32;
                    term.scroll_display(Scroll::Delta(lines));
                }
                // Keeps scrolling while the pointer stays still.
                ui.ctx().request_repaint();
            }
            let (point, side) = self.point_at(grid_origin, pos, term.grid().display_offset());
            if let Some(sel) = term.selection.as_mut() {
                sel.update(point, side);
            }
        } else if response.clicked_by(PointerButton::Primary) {
            self.term.lock().selection = None;
        } else if response.clicked_by(PointerButton::Middle) {
            // Middle click pastes the clipboard, or the current selection if the clipboard is empty.
            let clipboard = arboard::Clipboard::new().and_then(|mut c| c.get_text()).ok().filter(|t| !t.is_empty());
            if let Some(text) = clipboard.or_else(|| self.term.lock().selection_to_string()) {
                self.paste(&text, mode);
            }
        }
    }
}
