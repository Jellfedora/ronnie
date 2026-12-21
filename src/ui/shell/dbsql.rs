//! SQL in the database view: a table's content with the query typed above it, the SQL page and its
//! tabs, the results, the whole value of a cell, the suggestions under the word typed and the
//! history of what was run.

use gpui::{AnyElement, ClickEvent, Context, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, SharedString, Window, anchored, deferred, div, point, prelude::*, px};

use super::Shell;
use super::dbgrid::GridKind;
use super::dbpage::{SqlField, Suggest, accent_button, chip, field_box, loading, selection_bar, toggle_chip};
use crate::db::MAX_QUERY_ROWS;
use crate::dbview::complete::Kind as SKind;
use crate::dbview::history::Outcome;
use crate::i18n::Strings;
use crate::ui::Look;
use crate::ui::code::CodeEvent;
use crate::ui::colors::{self, Glass};

impl Shell {
    /// A table's content: the query field above it, its result or the rows (searched, paged, ticked,
    /// edited), the whole value of the cell clicked.
    pub(super) fn db_content_page(&mut self, key: u64, g: &Glass, t: &'static Strings, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.db_cell_field(key, window, cx);
        let p = self.db_mut(key)?;
        let (d, tb) = (p.core.db.clone()?, p.core.table.clone()?);
        let Some(rows) = p.core.rows.as_ref().filter(|r| r.db == d && r.table == tb) else { return Some(loading(g)) };
        let (offset, total, exact, order, shown) = (rows.offset, rows.total, rows.exact, rows.order.clone(), rows.result.rows.len() as u64);
        let result = rows.result.clone();
        let editor = p.table_sql.as_ref()?.e.clone();
        let search = p.fields.get("rows")?.e.clone();
        let running = p.core.sql_running;
        let table_query = p.core.table_query;
        let rows_loading = p.core.rows_loading;
        let limit = p.core.limit;
        let has_search = !p.core.search.is_empty();
        let selected = p.core.selected.len();
        let is_view = p.core.table_is_view();
        let focused = editor.read(cx).focus.is_focused(window);
        let empty_sql = p.core.table_sql.trim().is_empty();
        let run_hint = format!("{}  ({})", t.db_run, if cfg!(target_os = "macos") { "⌘ ↩" } else { "Ctrl+↩" });

        // A query on this table, typed right above its content.
        let sql = div()
            .flex()
            .items_start()
            .gap(px(8.))
            .flex_none()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(if focused { super::with_alpha_hsla(g.accent, 0.7) } else { g.edge })
            .bg(g.hover)
            .child(div().pt(px(6.)).text_size(px(11.5)).font_weight(FontWeight::BOLD).text_color(g.accent).child("SQL"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(4. * 19. + 12.))
                    .capture_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                        if this.db_sql_key(key, SqlField::Table, ev, window, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .child(editor),
            )
            .child(
                div()
                    .id("db-table-run")
                    .mt(px(4.))
                    .w(px(28.))
                    .h(px(24.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(g.accent)
                    .text_color(g.on_accent)
                    .cursor_pointer()
                    .when(running || empty_sql, |d| d.opacity(0.4))
                    .tooltip(super::tree::tooltip(run_hint))
                    .child("▶")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, t| p.core.run_table_sql(t)))),
            )
            .child(self.db_history_button(key, SqlField::Table, g, t, cx));
        let mut page = div().size_full().flex().flex_col().gap(px(8.)).child(sql);

        // Its result, instead of the rows, until "back to the rows".
        if table_query {
            page = page.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_none()
                    .child(div().text_size(px(12.5)).font_weight(FontWeight::BOLD).text_color(g.muted).child(t.db_query_result))
                    .when(running, |d| d.child("⏳").child(chip(g, "db-table-stop", &format!("■  {}", t.db_stop)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.cancel_query())))))
                    .child(div().flex_1())
                    .child(chip(g, "db-back-rows", &format!("✕  {}", t.db_back_to_rows)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.table_query = false)))),
            );
            let results = self.db_results(key, None, g, t, cx);
            return Some(page.child(div().flex_1().min_h_0().flex().flex_col().children(results)).into_any_element());
        }

        // Search, then paging.
        let from = if shown == 0 { 0 } else { offset + 1 };
        let total_text = if exact { total.to_string() } else { format!("~{total}") };
        let last = total.saturating_sub(1) / limit * limit;
        let nav = |id: &'static str, label: &'static str, enabled: bool, to: u64, cx: &mut Context<Self>| {
            chip(g, id, label).when(!enabled, |d| d.opacity(0.35)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if enabled {
                    this.db_do(key, cx, |p, _| p.core.go_rows(to));
                }
            }))
        };
        let mut bar = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_none()
            .child(field_box(g, search).w(px(240.)).flex_none())
            .when(has_search, |d| {
                d.child(chip(g, "db-search-clear", "✕").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.db_do(key, cx, |p, _| {
                        p.core.search_typed.clear();
                        p.core.search_rows(String::new());
                    })
                })))
            })
            .child(div().text_size(px(12.5)).text_color(g.muted).child(t.db_range.replace("{from}", &from.to_string()).replace("{to}", &(offset + shown).to_string()).replace("{total}", &total_text)))
            .when(rows_loading, |d| d.child("⏳").child(chip(g, "db-rows-stop", &format!("■  {}", t.db_stop)).tooltip(super::tree::tooltip(t.db_stop_hint)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.cancel_query())))))
            .when(!is_view, |d| d.child(chip(g, "db-insert", &format!("+  {}", t.db_insert_row)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.insert_row_dialog())))))
            .child(div().flex_1());
        for n in [50u64, 100, 500] {
            bar = bar.child(toggle_chip(g, SharedString::from(format!("db-limit-{n}")), &n.to_string(), limit == n).tooltip(super::tree::tooltip(t.db_per_page)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.set_limit(n)))));
        }
        bar = bar
            .child(div().w(px(6.)))
            .child(nav("db-first", "«", offset > 0, 0, cx))
            .child(nav("db-prev", "‹", offset > 0, offset.saturating_sub(limit), cx))
            .child(nav("db-next", "›", offset + shown < total, offset + limit, cx))
            .child(nav("db-last", "»", offset + shown < total, last, cx));
        page = page.child(bar);
        // Rows ticked: deleted.
        if selected > 0 {
            page = page.child(
                selection_bar(g)
                    .child(div().text_size(px(12.5)).child(t.db_selected.replace("{n}", &selected.to_string())))
                    .child(div().flex_1())
                    .child(chip(g, "db-rows-cancel", t.cancel).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.selected.clear()))))
                    .child(super::dbpage::danger_button(g, "db-rows-delete", &format!("🗑  {}", t.db_delete_rows)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, t| p.core.delete_ticked_rows(t))))),
            );
        } else {
            page = page.child(div().text_size(px(11.5)).text_color(super::with_alpha_hsla(g.muted, 0.8)).child(t.db_edit_hint));
        }
        if result.rows.is_empty() {
            page = page.child(div().text_size(px(13.)).text_color(g.muted).child(t.db_no_rows));
        } else {
            let selection: Vec<bool> = (0..result.rows.len()).map(|i| self.db_mut(key).is_some_and(|p| p.core.selected.contains(&i))).collect();
            let grid = self.db_grid(key, GridKind::Rows, SharedString::from(format!("db-rows-{d}-{tb}")), result.columns.clone(), result.rows.clone(), Some(selection), order, g, cx);
            page = page.child(div().flex_1().min_h_0().flex().child(grid));
        }
        let detail = self.db_detail(key, g, t, cx);
        Some(page.children(detail).into_any_element())
    }

    /// The whole value of the cell clicked last, with a button to copy it.
    fn db_detail(&mut self, key: u64, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (column, value) = self.db_mut(key)?.core.detail.clone()?;
        let copy = value.clone();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .flex_none()
                .p(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(g.edge)
                .bg(g.hover)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().text_size(px(12.)).font_weight(FontWeight::BOLD).text_color(g.muted).child(column))
                        .child(div().flex_1())
                        .child(chip(g, "db-detail-copy", t.db_copy).on_click(cx.listener(move |_, _: &ClickEvent, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy.clone())))))
                        .child(chip(g, "db-detail-close", "✕").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.detail = None)))),
                )
                .child(div().id("db-detail-text").max_h(px(70.)).overflow_y_scroll().font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).children(value.lines().map(|l| div().child(l.to_owned())).collect::<Vec<_>>()))
                .into_any_element(),
        )
    }

    /// The SQL page: its tabs, the editor of the one shown, run, lay out, the history, the results.
    pub(super) fn db_sql_page(&mut self, key: u64, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.db_mut(key)?;
        let k = p.core.sql_tab;
        let id = p.core.sql_tabs.get(k)?.id;
        let editor = p.sql.get(&id)?.e.clone();
        let several = p.core.sql_tabs.len() > 1;
        let tabs: Vec<(usize, u32, String, bool)> = p.core.sql_tabs.iter().enumerate().map(|(i, tab)| (i, tab.id, tab.sql.trim().to_owned(), p.core.sql_running && p.core.query_for == Some(tab.id))).collect();
        let running = p.core.sql_running;
        let running_here = p.core.running_here();
        let ready = p.core.ready();
        let empty = p.core.sql_tabs[k].sql.trim().is_empty();
        let in_db = p.core.db.clone();

        let mut strip = div().flex().flex_wrap().items_center().gap(px(4.)).flex_none();
        for (i, tab_id, sql, busy) in tabs {
            let on = i == k;
            let label = t.db_sql_tab.replace("{n}", &(tab_id + 1).to_string());
            let mut cell = div()
                .id(SharedString::from(format!("db-sql-tab-{tab_id}")))
                .h(px(26.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(12.5))
                .text_color(if on { g.text } else { g.muted })
                .when(on, |d| d.bg(g.picked).border_b_2().border_color(g.accent))
                .when(!on, |d| d.hover(|s| s.bg(g.hover)))
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.sql_tab = i)))
                .on_mouse_down(MouseButton::Middle, cx.listener(move |this, _: &MouseDownEvent, _, cx| this.db_do(key, cx, |p, _| p.core.close_sql_tab(i))));
            if !sql.is_empty() {
                cell = cell.tooltip(super::tree::tooltip(sql));
            }
            if busy {
                cell = cell.child(div().size(px(7.)).rounded_full().bg(g.accent));
            } else if several {
                cell = cell.child(
                    div()
                        .id(SharedString::from(format!("db-sql-close-{tab_id}")))
                        .size(px(16.))
                        .rounded(px(4.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(10.))
                        .text_color(g.muted)
                        .hover(|s| s.bg(g.hover).text_color(g.text))
                        .tooltip(super::tree::tooltip(t.db_sql_tab_close))
                        .child("✕")
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.db_do(key, cx, |p, _| p.core.close_sql_tab(i));
                        })),
                );
            }
            strip = strip.child(cell);
        }
        strip = strip.child(super::dbpage::icon_button(g, "db-sql-new", "plus", t.db_sql_tab_new).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.new_sql_tab()))));

        let run_key = if cfg!(target_os = "macos") { "⌘ ↩" } else { "Ctrl+↩" };
        let format_key = if cfg!(target_os = "macos") { "⌘ ⇧ F" } else { "Ctrl+Shift+F" };
        let buttons = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .flex_none()
            .child(accent_button(g, "db-sql-run", &format!("▶  {}   {run_key}", t.db_run)).when(running || !ready, |d| d.opacity(0.4)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.db_do(key, cx, |p, t| {
                    if !p.core.sql_running {
                        p.core.run_sql(t);
                    }
                })
            })))
            .when(running_here, |d| d.child("⏳").child(chip(g, "db-sql-stop", &format!("■  {}", t.db_stop)).tooltip(super::tree::tooltip(t.db_stop_hint)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.cancel_query())))))
            .child(chip(g, "db-sql-format", &format!("{}   {format_key}", t.db_format)).when(empty, |d| d.opacity(0.4)).tooltip(super::tree::tooltip(t.db_format_hint)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.format_sql_tab()))))
            .when_some(in_db, |d, db| d.child(div().text_size(px(12.)).text_color(g.muted).child(t.db_in_database.replace("{db}", &db))))
            .child(div().flex_1())
            .child(self.db_history_button(key, SqlField::Tab(id), g, t, cx));
        let edit = div()
            .h(px(220.))
            .flex_none()
            .p(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(g.edge)
            .bg(g.hover)
            .capture_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                if this.db_sql_key(key, SqlField::Tab(id), ev, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(editor);
        let results = self.db_results(key, Some(id), g, t, cx);
        Some(div().size_full().flex().flex_col().gap(px(8.)).child(strip).child(edit).child(buttons).child(div().flex_1().min_h_0().flex().flex_col().children(results)).into_any_element())
    }

    /// The last query's results: a grid per result with rows, a count of the rows changed otherwise,
    /// or the error. Those of a SQL tab (by id), else of the query above a table.
    fn db_results(&mut self, key: u64, tab: Option<u32>, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.db_mut(key)?;
        let out = match tab {
            Some(id) => p.core.sql_tabs.iter().find(|x| x.id == id)?.out.clone(),
            None => p.core.table_out.clone(),
        };
        let (results, elapsed, error) = out?;
        let ok = colors::hsla(cx.global::<Look>().theme.ansi[2]);
        if let Some(e) = error {
            return Some(
                div()
                    .p(px(10.))
                    .rounded(px(8.))
                    .bg(super::with_alpha_hsla(colors::danger(), 0.12))
                    .border_1()
                    .border_color(super::with_alpha_hsla(colors::danger(), 0.5))
                    .font_family(crate::ui::pane::mono_font())
                    .text_size(px(12.5))
                    .text_color(colors::danger())
                    .children(e.lines().map(|l| div().child(l.to_owned())).collect::<Vec<_>>())
                    .into_any_element(),
            );
        }
        let ms = elapsed.as_secs_f64() * 1000.;
        let mut list = div().id(SharedString::from(format!("db-results-{tab:?}"))).size_full().overflow_y_scroll().flex().flex_col().gap(px(4.));
        for (i, r) in results.iter().enumerate() {
            let head = if r.columns.is_empty() {
                t.db_affected.replace("{n}", &r.affected.to_string())
            } else {
                let mut h = t.db_result_rows.replace("{n}", &r.rows.len().to_string());
                if r.truncated {
                    h.push_str(&format!("  {}", t.db_truncated.replace("{n}", &MAX_QUERY_ROWS.to_string())));
                }
                h
            };
            let has_rows = !r.columns.is_empty() && !r.rows.is_empty();
            let result = r.clone();
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(12.5)).text_color(ok).child(format!("✓  {head}   ·   {ms:.1} ms")))
                    .when(has_rows, |d| d.child(chip(g, SharedString::from(format!("db-csv-{tab:?}-{i}")), "⤓  CSV").tooltip(super::tree::tooltip(t.db_export_csv)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.save_result_csv(result.clone())))))),
            );
            if has_rows {
                let h = ((r.rows.len() as f32 + 1.) * 26. + 20.).min(360.);
                let grid = self.db_grid(key, GridKind::Result(tab, i), SharedString::from(format!("db-res-{tab:?}-{i}")), r.columns.clone(), r.rows.clone(), None, None, g, cx);
                list = list.child(div().h(px(h)).flex_none().flex().child(grid));
            }
            list = list.child(div().h(px(8.)));
        }
        let detail = self.db_detail(key, g, t, cx);
        Some(list.children(detail).into_any_element())
    }

    /// The history button of a SQL field.
    fn db_history_button(&mut self, key: u64, field: SqlField, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> AnyElement {
        let empty = self.db_mut(key).is_none_or(|p| p.core.history.is_empty());
        div()
            .id(SharedString::from(format!("db-history-{field:?}")))
            .size(px(26.))
            .flex_none()
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(empty, |d| d.opacity(0.35))
            .hover(|s| s.bg(g.hover))
            .tooltip(super::tree::tooltip(t.db_history))
            .child(crate::ui::icons::icon("clock", 14., g.muted))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.db_do(key, cx, |p, _| {
                        if !p.core.history.is_empty() {
                            p.history = if p.history.is_some() { None } else { Some((field, ev.position)) };
                        }
                    })
                }),
            )
            .into_any_element()
    }

    /// A key in a SQL field: ⌘ ↩ runs, ⌘ ⇧ F lays out, ⌃ Space suggests; while suggestions show, ↑ ↓
    /// move in them, Tab (or ↩ after the arrows) takes one, Escape closes them; ⌘ S saves the code.
    pub(super) fn db_sql_key(&mut self, key: u64, field: SqlField, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let command = if cfg!(target_os = "macos") { m.platform } else { m.control };
        let t = self.config.settings.language.strings();
        let Some(p) = self.db_mut(key) else { return false };
        let shown = p.suggest.as_ref().filter(|s| s.field == field).map(|s| (s.shown.items.len(), s.chosen));
        match k.key.as_str() {
            "enter" if command => {
                match field {
                    SqlField::Table => p.core.run_table_sql(t),
                    SqlField::Tab(_) => {
                        if !p.core.sql_running {
                            p.core.run_sql(t);
                        }
                    }
                    SqlField::Code => return false,
                }
                p.suggest = None;
            }
            "f" if command && m.shift && matches!(field, SqlField::Tab(_)) => p.core.format_sql_tab(),
            "s" if command && field == SqlField::Code => p.core.object_act(crate::dbview::objects::Act::Save, t),
            "space" if m.control => {
                p.suggest = None;
                self.db_suggest(key, field, true, window, cx);
            }
            "down" | "up" if shown.is_some() => {
                let (n, _) = shown.unwrap_or_default();
                if let Some(s) = &mut p.suggest {
                    s.pick = if k.key == "down" { (s.pick + 1) % n } else { (s.pick + n - 1) % n };
                    s.chosen = true;
                }
            }
            "tab" if shown.is_some() && !m.shift => self.db_take_suggestion(key, None, window, cx),
            "enter" if shown.is_some_and(|(_, chosen)| chosen) => self.db_take_suggestion(key, None, window, cx),
            "escape" if shown.is_some() => p.suggest = None,
            _ => return false,
        }
        cx.notify();
        true
    }

    /// A SQL field changed: its suggestions follow, the columns of the database are asked for.
    pub(super) fn db_sql_event(&mut self, key: u64, field: SqlField, ev: &CodeEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            CodeEvent::Changed => {
                if let Some(p) = self.db_mut(key) {
                    p.core.typing_sql();
                }
                let forced = self.db_mut(key).and_then(|p| p.suggest.as_ref()).is_some_and(|s| s.field == field && s.forced);
                self.db_suggest(key, field, forced, window, cx);
            }
            CodeEvent::Menu(at) => {
                use crate::ui::code::EditOp;
                let t = self.config.settings.language.strings();
                let has = self.db_field_editor(key, field).is_some_and(|e| !e.read(cx).selection().is_empty());
                let mac = cfg!(target_os = "macos");
                let k = |c: char| if mac { format!("⌘ {c}") } else { format!("Ctrl+{c}") };
                let item = |label: &str, hint: String, enabled: bool, op: EditOp| super::panebar::Entry::Item { label: label.to_owned(), hint, enabled, action: super::panebar::PaneAction::Db(super::dbpage::DbAct::Edit(key, field, op)), checked: None, mono: false };
                let entries = vec![
                    item(t.cut, k('X'), has, EditOp::Cut),
                    item(t.copy, k('C'), has, EditOp::Copy),
                    item(t.paste, k('V'), true, EditOp::Paste),
                    super::panebar::Entry::Separator,
                    item(t.select_all, k('A'), true, EditOp::SelectAll),
                ];
                self.menu = Some(super::panebar::Menu::new(*at, entries));
                cx.notify();
            }
        }
    }

    pub(super) fn db_field_editor(&mut self, key: u64, field: SqlField) -> Option<gpui::Entity<crate::ui::code::CodeEditor>> {
        let p = self.db_mut(key)?;
        match field {
            SqlField::Table => p.table_sql.as_ref().map(|b| b.e.clone()),
            SqlField::Tab(id) => p.sql.get(&id).map(|b| b.e.clone()),
            SqlField::Code => p.code.as_ref().map(|(_, b)| b.e.clone()),
        }
    }

    /// The suggestions for the word at the cursor of a SQL field.
    fn db_suggest(&mut self, key: u64, field: SqlField, forced: bool, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.db_field_editor(key, field) else { return };
        let (text, cursor) = {
            let e = editor.read(cx);
            (e.text().to_owned(), e.selection().end)
        };
        let Some(p) = self.db_mut(key) else { return };
        let db = (field == SqlField::Code).then(|| p.core.code.as_ref().map(|c| c.db.clone())).flatten();
        let fresh = p.core.complete(&text, cursor, forced, db.as_deref());
        let was = p.suggest.take().filter(|s| s.field == field);
        p.suggest = fresh.map(|shown| {
            // The one picked stays picked if it is still there.
            let kept = was.as_ref().and_then(|w| w.shown.items.get(w.pick)).and_then(|pk| shown.items.iter().position(|s| s.insert == pk.insert));
            Suggest { field, pick: kept.unwrap_or(0), chosen: kept.is_some() && was.as_ref().is_some_and(|w| w.chosen), forced, shown }
        });
        cx.notify();
    }

    /// The suggestion picked (or `pick`) written in place of the word.
    fn db_take_suggestion(&mut self, key: u64, pick: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.db_mut(key) else { return };
        let Some(s) = p.suggest.take() else { return };
        let Some(item) = s.shown.items.get(pick.unwrap_or(s.pick)).cloned() else { return };
        let Some(editor) = self.db_field_editor(key, s.field) else { return };
        let (start, end) = (s.shown.start, s.shown.end);
        editor.update(cx, |e, cx| {
            let len = e.text().len();
            if end > len || !e.text().is_char_boundary(start) || !e.text().is_char_boundary(end) {
                return;
            }
            e.replace_range(start..end, &item.insert, cx);
            // The cursor inside the parentheses of a function.
            let at = start + item.insert.len() - item.back;
            e.select(at..at, cx);
        });
        let focus = editor.read(cx).focus.clone();
        window.focus(&focus);
        cx.notify();
    }

    /// The lists over the view: the suggestions under the word typed, the history.
    pub(super) fn db_popups(&mut self, key: u64, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mut out = div();
        let mut any = false;
        if let Some(list) = self.db_suggestions(key, g, t, cx) {
            out = out.child(list);
            any = true;
        }
        if let Some(list) = self.db_history_list(key, g, t, cx) {
            out = out.child(list);
            any = true;
        }
        any.then(|| out.into_any_element())
    }

    fn db_suggestions(&mut self, key: u64, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        let field = self.db_mut(key)?.suggest.as_ref()?.field;
        let editor = self.db_field_editor(key, field)?;
        let caret = editor.read(cx).caret;
        // The field lost the keyboard: no list.
        let Some(caret) = caret else {
            self.db_mut(key)?.suggest = None;
            return None;
        };
        let theme = cx.global::<Look>().theme.clone();
        let s = self.db_mut(key)?.suggest.as_ref()?;
        let width = 380.;
        let mut rows = div().id("db-suggest-rows").max_h(px(22. * 10.)).overflow_y_scroll().flex().flex_col();
        for (i, item) in s.shown.items.iter().enumerate() {
            let (letter, color) = match item.kind {
                SKind::Table => ("T", theme.ansi[4]),
                SKind::View => ("V", theme.ansi[4]),
                SKind::Column => ("C", theme.ansi[2]),
                SKind::Keyword => ("K", theme.ansi[5]),
                SKind::Function => ("F", theme.ansi[3]),
                SKind::Database => ("D", theme.ansi[6]),
            };
            let color = colors::hsla(color);
            let on = i == s.pick;
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("db-suggest-{i}")))
                    .h(px(22.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(6.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(super::with_alpha_hsla(g.accent, 0.28)))
                    .when(!on, |d| d.hover(|s| s.bg(g.hover)))
                    .child(div().size(px(16.)).flex_none().rounded(px(3.)).bg(super::with_alpha_hsla(color, 0.22)).text_color(color).text_size(px(10.5)).font_family(crate::ui::pane::mono_font()).flex().items_center().justify_center().child(letter))
                    .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).child(item.label.clone()))
                    .child(div().max_w(px(width * 0.45)).overflow_hidden().text_ellipsis().whitespace_nowrap().font_family(crate::ui::pane::mono_font()).text_size(px(11.5)).text_color(g.muted).child(item.detail.clone()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.db_take_suggestion(key, Some(i), window, cx);
                        }),
                    ),
            );
        }
        let panel = div()
            .w(px(width))
            .p(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(g.edge)
            .bg(g.panel)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(rows)
            .child(div().px(px(4.)).text_size(px(11.)).text_color(g.muted).child(t.sql_complete_hint));
        Some(deferred(anchored().position(point(caret.left() - px(6.), caret.bottom() + px(4.))).child(panel)).with_priority(2).into_any_element())
    }

    /// The history of what was run: searched, each entry with when, where and how it went.
    fn db_history_list(&mut self, key: u64, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        use chrono::TimeZone as _;
        let p = self.db_mut(key)?;
        let (field, at) = p.history?;
        let search = p.fields.get("history")?.e.clone();
        let needle = p.core.history_filter.trim().to_lowercase();
        let theme = cx.global::<Look>().theme.clone();
        let (ok, _) = (colors::hsla(theme.ansi[2]), ());
        let entries: Vec<_> = p.core.history.iter().filter(|e| needle.is_empty() || e.sql.to_lowercase().contains(&needle) || e.db.as_deref().is_some_and(|d| d.to_lowercase().contains(&needle))).take(200).cloned().collect();
        let mut list = div().id("db-history-list").max_h(px(420.)).overflow_y_scroll().flex().flex_col();
        for (i, entry) in entries.into_iter().enumerate() {
            let line: String = entry.sql.split_whitespace().collect::<Vec<_>>().join(" ");
            let short: String = if line.chars().count() > 90 { format!("{}…", line.chars().take(90).collect::<String>()) } else { line };
            let mut meta = Vec::new();
            if entry.at > 0
                && let Some(d) = chrono::Local.timestamp_opt(entry.at, 0).single()
            {
                meta.push(d.format("%d/%m %H:%M").to_string());
            }
            if let Some(d) = &entry.db {
                meta.push(d.clone());
            }
            if entry.ui {
                meta.push(t.db_history_ui.to_owned());
            }
            let (status, color) = match &entry.outcome {
                Some(Outcome::Rows(n)) => (t.db_result_rows.replace("{n}", &n.to_string()), ok),
                Some(Outcome::Affected(n)) => (t.db_affected.replace("{n}", &n.to_string()), ok),
                Some(Outcome::Error(_)) => (t.db_history_failed.to_owned(), colors::danger()),
                None => (String::new(), g.muted),
            };
            let ms = entry.ms.map(|ms| format!("{ms} ms")).unwrap_or_default();
            let hover = match &entry.outcome {
                Some(Outcome::Error(e)) => format!("{}\n\n{e}", entry.sql),
                _ => entry.sql.clone(),
            };
            let sql = entry.sql.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("db-history-{i}")))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .p(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .border_b_1()
                    .border_color(g.edge)
                    .hover(|s| s.bg(g.hover))
                    .tooltip(super::tree::tooltip(hover))
                    .child(div().flex().gap(px(8.)).text_size(px(11.5)).child(div().flex_1().text_color(g.muted).child(meta.join("  ·  "))).child(div().text_color(color).child(status)).child(div().text_color(g.muted).child(ms)))
                    .child(code_box_line(&short))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let sql = sql.clone();
                        this.db_do(key, cx, |p, _| {
                            match field {
                                SqlField::Table => p.core.table_sql = sql,
                                SqlField::Tab(id) => {
                                    if let Some(tab) = p.core.sql_tabs.iter_mut().find(|x| x.id == id) {
                                        tab.sql = sql;
                                    }
                                }
                                SqlField::Code => {}
                            }
                            p.history = None;
                        })
                    })),
            );
        }
        let panel = div()
            .id("db-history")
            .w(px(560.))
            .p(px(10.))
            .rounded(px(12.))
            .border_1()
            .border_color(g.edge)
            .bg(g.panel)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(6.))
            .on_mouse_down_out(cx.listener(move |this, _: &MouseDownEvent, _, cx| this.db_do(key, cx, |p, _| p.history = None)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_1().text_size(px(13.5)).font_weight(FontWeight::BOLD).child(t.db_history))
                    .child(div().id("db-history-clear").px(px(6.)).rounded(px(4.)).cursor_pointer().text_size(px(12.)).text_color(colors::danger()).hover(|s| s.bg(g.hover)).child(t.db_history_clear).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.db_do(key, cx, |p, _| {
                            p.core.clear_history();
                            p.history = None;
                        })
                    }))),
            )
            .child(field_box(g, search))
            .child(list);
        Some(deferred(anchored().position(point(at.x - px(540.), at.y + px(14.))).snap_to_window().child(panel)).with_priority(2).into_any_element())
    }
}

/// One line of SQL, monospace.
fn code_box_line(text: &str) -> AnyElement {
    div().font_family(crate::ui::pane::mono_font()).text_size(px(12.)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(text.to_owned()).into_any_element()
}

