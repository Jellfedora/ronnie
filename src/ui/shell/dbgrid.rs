//! A grid of values of the database view: fixed header (clicked to sort a table's rows), rows laid
//! out only when in sight, scrolled sideways when wide, NULL shown apart; rows ticked with boxes on the
//! left; a cell clicked shows its whole value, double-clicked is edited in place, right-clicked has
//! its menu.

use std::rc::Rc;

use gpui::{AnyElement, ClickEvent, Context, FontWeight, MouseButton, MouseDownEvent, SharedString, div, prelude::*, px, uniform_list};

use super::Shell;
use super::dbpage::{Bound, DbAct, checkbox};
use super::panebar::{Entry, Menu, PaneAction};
use crate::db::Cell;
use crate::ui::Look;
use crate::ui::colors::{self, Glass};
use crate::ui::field::Field;

const ROW_H: f32 = 26.;
const CHECK_W: f32 = 34.;
/// The width of a character of the grid's font (monospace 12.5).
const CHAR_W: f32 = 7.6;

/// What a grid shows, which tells what its clicks do.
#[derive(Clone)]
pub(super) enum GridKind {
    /// A database's tables (their names): ticked, opened.
    Tables(Vec<String>),
    /// A table's rows: sorted, ticked, edited.
    Rows,
    /// A table's columns: double-clicked to change one.
    Columns,
    /// The server's accounts: picked.
    Users(Vec<(String, String)>),
    /// A query's result (of a SQL tab, by id; else above a table) and its number.
    Result(Option<u32>, usize),
    Plain,
}

impl Shell {
    /// A grid of `columns` and `rows`; `selection`: rows ticked (a box each); `sort`: the column the rows
    /// are sorted by (and whether ascending).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn db_grid(&mut self, key: u64, kind: GridKind, id: SharedString, columns: Vec<String>, rows: Vec<Vec<Cell>>, selection: Option<Vec<bool>>, sort: Option<(String, bool)>, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let check_w = if selection.is_some() { CHECK_W } else { 0. };
        let widths: Vec<f32> = (0..columns.len())
            .map(|c| {
                let longest = rows.iter().take(80).map(|r| r.get(c).map_or(4, |v| v.text().chars().count().min(60))).max().unwrap_or(0).max(columns[c].chars().count() + 2);
                (longest as f32 * CHAR_W + 22.).clamp(56., 380.)
            })
            .collect();
        let total_w: f32 = widths.iter().sum::<f32>() + check_w;
        let editing = self.db_mut(key).and_then(|p| p.cell.as_ref().map(|(b, _)| b.e.clone()).zip(p.core.editing.as_ref().map(|e| (e.row, e.col))));
        let editing = if matches!(kind, GridKind::Rows) { editing } else { None };

        // The header.
        let mut head = div().h(px(ROW_H + 2.)).flex_none().flex().bg(g.hover).border_b_1().border_color(g.edge).w(px(total_w));
        if let Some(sel) = &selection {
            let all = !sel.is_empty() && sel.iter().all(|s| *s);
            let some = sel.iter().any(|s| *s) && !all;
            let k = kind.clone();
            head = head.child(
                div()
                    .id(SharedString::from(format!("{id}-all")))
                    .w(px(check_w))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(checkbox(g, all, some))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_tick_all(key, &k, !all, cx))),
            );
        }
        for (c, name) in columns.iter().enumerate() {
            let arrow = match &sort {
                Some((s, asc)) if s == name => {
                    if *asc {
                        " ▲"
                    } else {
                        " ▼"
                    }
                }
                _ => "",
            };
            let sortable = matches!(kind, GridKind::Rows);
            let col = name.clone();
            head = head.child(
                div()
                    .id(SharedString::from(format!("{id}-h{c}")))
                    .w(px(widths[c]))
                    .flex_none()
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .when(c > 0, |d| d.border_l_1().border_color(g.edge))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .when(sortable, |d| d.cursor_pointer().hover(|s| s.text_color(g.accent)))
                    .child(format!("{name}{arrow}"))
                    .when(sortable, |d| d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.sort_rows(col.clone()))))),
            );
        }

        // The rows, laid out when in sight.
        let rows = Rc::new(rows);
        let widths = Rc::new(widths);
        let selection = Rc::new(selection);
        let count = rows.len();
        let list_id = id.clone();
        let list = uniform_list(
            id.clone(),
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                let g = cx.global::<Look>().glass.clone();
                let theme = cx.global::<Look>().theme.clone();
                range.map(|i| this.db_grid_row(key, &kind, &list_id, i, &rows, &widths, &selection, editing.clone(), &g, &theme, cx)).collect()
            }),
        )
        .w(px(total_w))
        .flex_1();
        div()
            .id(SharedString::from(format!("{id}-x")))
            .size_full()
            .min_h(px(80.))
            .rounded(px(8.))
            .border_1()
            .border_color(g.edge)
            .overflow_x_scroll()
            .child(div().min_w_full().w(px(total_w)).h_full().flex().flex_col().child(head).child(list))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn db_grid_row(&mut self, key: u64, kind: &GridKind, id: &SharedString, i: usize, rows: &Rc<Vec<Vec<Cell>>>, widths: &Rc<Vec<f32>>, selection: &Rc<Option<Vec<bool>>>, editing: Option<(gpui::Entity<Field>, (usize, usize))>, g: &Glass, theme: &crate::theme::Theme, cx: &mut Context<Self>) -> AnyElement {
        let ticked = selection.as_ref().as_ref().and_then(|s| s.get(i).copied()).unwrap_or(false);
        let mut row = div()
            .id(SharedString::from(format!("{id}-r{i}")))
            .h(px(ROW_H))
            .flex()
            .when(ticked, |d| d.bg(with(g.accent, 0.16)))
            .when(!ticked && i % 2 == 1, |d| d.bg(with(g.hover, 0.5)))
            .hover(|s| s.bg(with(g.accent, 0.08)));
        if selection.is_some() {
            let k = kind.clone();
            row = row.child(
                div()
                    .id(SharedString::from(format!("{id}-c{i}")))
                    .w(px(CHECK_W))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(checkbox(g, ticked, false))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.db_tick(key, &k, i, cx);
                    })),
            );
        }
        let values = &rows[i];
        for (c, w) in widths.iter().enumerate() {
            // The cell edited: a field in its place.
            if let Some((field, _)) = editing.as_ref().filter(|(_, at)| *at == (i, c)) {
                row = row.child(div().w(px(*w)).flex_none().px(px(6.)).flex().items_center().border_1().border_color(g.accent).rounded(px(3.)).bg(g.panel).font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).child(field.clone()));
                continue;
            }
            let value = values.get(c).cloned().unwrap_or(Cell::Null);
            let (text, color, italic) = match &value {
                Cell::Null => ("NULL".to_owned(), with(g.muted, 0.7), true),
                Cell::Bytes(_) => (value.text(), colors::hsla(theme.ansi[5]), false),
                Cell::Text(s) => (s.replace(['\n', '\r'], " ⏎ "), g.text, false),
            };
            let (k1, k2) = (kind.clone(), kind.clone());
            row = row.child(
                div()
                    .id(SharedString::from(format!("{id}-{i}-{c}")))
                    .w(px(*w))
                    .flex_none()
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .when(c > 0, |d| d.border_l_1().border_color(with(g.edge, 0.5)))
                    .font_family(crate::ui::pane::mono_font())
                    .text_size(px(12.5))
                    .text_color(color)
                    .when(italic, |d| d.italic())
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(text)
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| this.db_cell_click(key, &k1, i, c, ev.click_count() >= 2, cx)))
                    .when(matches!(kind, GridKind::Rows), |d| d.on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.db_cell_menu(key, &k2, i, c, ev.position, cx)))),
            );
        }
        row.into_any_element()
    }

    /// A row ticked or not.
    fn db_tick(&mut self, key: u64, kind: &GridKind, i: usize, cx: &mut Context<Self>) {
        let kind = kind.clone();
        self.db_do(key, cx, |p, _| match kind {
            GridKind::Tables(names) => {
                if let Some(name) = names.get(i)
                    && !p.core.ticked.1.remove(name)
                {
                    p.core.ticked.1.insert(name.clone());
                }
            }
            GridKind::Rows => {
                if !p.core.selected.remove(&i) {
                    p.core.selected.insert(i);
                }
            }
            _ => {}
        });
    }

    /// Every row ticked, or none.
    fn db_tick_all(&mut self, key: u64, kind: &GridKind, on: bool, cx: &mut Context<Self>) {
        let kind = kind.clone();
        self.db_do(key, cx, |p, _| match kind {
            GridKind::Tables(names) => {
                for n in names {
                    if on {
                        p.core.ticked.1.insert(n);
                    } else {
                        p.core.ticked.1.remove(&n);
                    }
                }
            }
            GridKind::Rows => {
                let n = p.core.rows.as_ref().map_or(0, |r| r.result.rows.len());
                p.core.selected = if on { (0..n).collect() } else { Default::default() };
            }
            _ => {}
        });
    }

    fn db_cell_click(&mut self, key: u64, kind: &GridKind, row: usize, col: usize, double: bool, cx: &mut Context<Self>) {
        let kind = kind.clone();
        self.db_do(key, cx, |p, _| {
            let core = &mut p.core;
            match kind {
                GridKind::Tables(names) => {
                    if let (Some(d), Some(name)) = (core.db.clone(), names.get(row)) {
                        core.select_table(&d, name);
                    }
                }
                GridKind::Users(accounts) => {
                    if let Some((u, h)) = accounts.get(row).cloned() {
                        core.pick_user(u, h);
                    }
                }
                GridKind::Columns if double => core.edit_column_dialog(row),
                GridKind::Rows if double => core.edit_cell(row, col, false),
                GridKind::Rows => {
                    if let Some(r) = &core.rows
                        && let (Some(name), Some(v)) = (r.result.columns.get(col), r.result.rows.get(row).and_then(|v| v.get(col)))
                    {
                        core.detail = Some((name.clone(), v.text()));
                    }
                }
                GridKind::Result(tab, n) => {
                    let out = match tab {
                        Some(id) => core.sql_tabs.iter().find(|x| x.id == id).and_then(|x| x.out.as_ref()),
                        None => core.table_out.as_ref(),
                    };
                    if let Some(r) = out.and_then(|o| o.0.get(n))
                        && let (Some(name), Some(v)) = (r.columns.get(col), r.rows.get(row).and_then(|v| v.get(col)))
                    {
                        core.detail = Some((name.clone(), v.text()));
                    }
                }
                _ => {}
            }
        });
    }

    fn db_cell_menu(&mut self, key: u64, _kind: &GridKind, row: usize, col: usize, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let item = |label: &str, act: DbAct| Entry::item_owned(label.to_owned(), PaneAction::Db(act));
        let entries = vec![
            item(t.db_copy, DbAct::CellCopy(key, row, col)),
            item(t.edit, DbAct::CellEdit(key, row, col, false)),
            item(t.db_edit_window, DbAct::CellEdit(key, row, col, true)),
            item(t.db_set_null, DbAct::CellNull(key, row, col)),
        ];
        self.menu = Some(Menu::new(at, entries));
        cx.notify();
    }

    /// The field of the cell edited in place: made when it starts, Enter writes it, Escape or a click
    /// elsewhere gives up.
    pub(super) fn db_cell_field(&mut self, key: u64, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(p) = self.db_mut(key) else { return };
        let fresh = p.core.editing.as_ref().filter(|e| e.fresh).map(|e| e.text.clone());
        if p.core.editing.is_none() {
            p.cell = None;
            return;
        }
        if let Some(text) = fresh {
            let field = cx.new(|cx| {
                let mut f = Field::new("", cx);
                f.set_text(text.clone(), cx);
                f
            });
            let sub = cx.subscribe_in(&field, window, move |this, _, ev: &crate::ui::field::FieldEvent, window, cx| {
                use crate::ui::field::FieldEvent;
                match ev {
                    FieldEvent::Submit { .. } => this.db_do(key, cx, |p, _| p.core.finish_edit(true)),
                    FieldEvent::Cancel => this.db_do(key, cx, |p, _| p.core.finish_edit(false)),
                    _ => {}
                }
                if !matches!(ev, FieldEvent::Changed) {
                    window.focus(&this.focus);
                }
            });
            window.focus(&field.read(cx).focus.clone());
            if let Some(p) = self.db_mut(key) {
                if let Some(e) = &mut p.core.editing {
                    e.fresh = false;
                }
                p.cell = Some((Bound::new(field, text), false));
                p._subs.push(sub);
            }
            return;
        }
        let Some(p) = self.db_mut(key) else { return };
        let Some((b, had)) = &mut p.cell else { return };
        let focused = b.e.read(cx).focus.is_focused(window);
        if let Some(e) = &mut p.core.editing {
            e.text = b.e.read(cx).text().to_owned();
        }
        if focused {
            *had = true;
        } else if *had {
            // Clicked elsewhere: given up.
            p.core.finish_edit(false);
            p.cell = None;
        }
    }
}

fn with(c: gpui::Hsla, alpha: f32) -> gpui::Hsla {
    gpui::Hsla { a: c.a * alpha, ..c }
}
