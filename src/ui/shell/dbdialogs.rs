//! The windows of the database view: a new database, table, account; a table renamed; a row added; a
//! long value edited; a column changed; an account's password and rights; an export's or import's
//! options; a change's SQL reviewed; a destruction confirmed; a routine run; changes given up.

use gpui::{AnyElement, BoxShadow, ClickEvent, Context, FontWeight, SharedString, Window, div, point, prelude::*, px};

use super::dbpage::{Bound, checkbox, chip, code_box, field_box, sql_editor};
use super::{Shell, glass_panel, with_alpha_hsla};
use crate::dbview::objects::ObjectDialog;
use crate::dbview::{Access, Dialog, FieldMode, NewColumn, column_types, textual};
use crate::i18n::Strings;
use crate::ui::colors::{self, Glass};
use crate::ui::field::{Field, FieldEvent};

/// The strings of a dialog typed in fields, by name.
fn dialog_strings(dialog: &mut Dialog) -> Vec<(String, &mut String, bool)> {
    match dialog {
        Dialog::NewDatabase { name, .. } | Dialog::RenameTable { name, .. } => vec![("name".into(), name, false)],
        Dialog::NewTable { name, columns, .. } => {
            let mut out = vec![("name".to_owned(), name, false)];
            for (i, c) in columns.iter_mut().enumerate() {
                out.push((format!("c{i}name"), &mut c.name, false));
                out.push((format!("c{i}kind"), &mut c.kind, false));
                out.push((format!("c{i}default"), &mut c.default, false));
            }
            out
        }
        Dialog::Insert(fields) => fields.iter_mut().enumerate().map(|(i, f)| (format!("f{i}"), &mut f.text, false)).collect(),
        Dialog::NewUser { user, host, password, .. } => vec![("user".into(), user, false), ("host".into(), host, false), ("password".into(), password, true)],
        Dialog::Password { password, .. } => vec![("password".into(), password, true)],
        Dialog::Column(c) => vec![("name".into(), &mut c.name, false), ("kind".into(), &mut c.kind, false), ("default".into(), &mut c.default, false), ("comment".into(), &mut c.comment, false)],
        _ => Vec::new(),
    }
}

/// What a dialog is, for its fields: made again when it changes.
fn dialog_id(dialog: &Dialog) -> String {
    match dialog {
        Dialog::NewDatabase { .. } => "newdb".into(),
        Dialog::Transfer { .. } => "transfer".into(),
        Dialog::NewTable { columns, .. } => format!("newtable-{}", columns.len()),
        Dialog::RenameTable { old, .. } => format!("rename-{old}"),
        Dialog::Insert(f) => format!("insert-{}", f.len()),
        Dialog::Cell { row, col, .. } => format!("cell-{row}-{col}"),
        Dialog::NewUser { .. } => "newuser".into(),
        Dialog::Password { user, host, .. } => format!("password-{user}@{host}"),
        Dialog::Grant { user, host, .. } => format!("grant-{user}@{host}"),
        Dialog::Column(c) => format!("column-{:?}", c.original),
        Dialog::Confirm { sql, .. } => format!("confirm-{}", sql.len()),
        Dialog::Review(c) => format!("review-{}", c.sql.len()),
    }
}

impl Shell {
    /// The fields of the dialog open made (again when it changes), and kept in step with it.
    pub(super) fn db_dialog_fields(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.db_mut(key) else { return };
        let id = p.core.dialog.as_ref().map(dialog_id).or_else(|| match &p.core.object_dialog {
            Some(ObjectDialog::Run { routine, .. }) => Some(format!("run-{}", routine.name)),
            _ => None,
        });
        if id != p.dialog_for {
            p.dialog.clear();
            p.dialog_area = None;
            p.picker = None;
            p.dialog_for = id.clone();
            let Some(id) = id else { return };
            // The fields, with their text.
            let mut wanted: Vec<(String, String, bool)> = match &mut p.core.dialog {
                Some(d) => dialog_strings(d).into_iter().map(|(k, v, secret)| (k, v.clone(), secret)).collect(),
                None => Vec::new(),
            };
            if let Some(ObjectDialog::Run { values, .. }) = &p.core.object_dialog {
                wanted = values.iter().enumerate().map(|(i, (v, _))| (format!("v{i}"), v.clone(), false)).collect();
            }
            let area = match &p.core.dialog {
                Some(Dialog::Cell { text, .. }) => Some(text.clone()),
                _ => None,
            };
            let single = id == "newdb" || id.starts_with("rename-");
            let mut first = None;
            for (name, text, secret) in wanted {
                let field = cx.new(|cx| {
                    let f = Field::new("", cx);
                    let mut f = if secret { f.secret() } else { f };
                    f.set_text(text.clone(), cx);
                    f
                });
                let sub = cx.subscribe_in(&field, window, move |this, _, ev: &FieldEvent, window, cx| match ev {
                    FieldEvent::Submit { .. } if single => this.db_dialog_done(key, true, window, cx),
                    FieldEvent::Cancel => this.db_dialog_done(key, false, window, cx),
                    _ => {}
                });
                first.get_or_insert(field.read(cx).focus.clone());
                if let Some(p) = self.db_mut(key) {
                    p.dialog.insert(name, Bound::new(field, text));
                    p._subs.push(sub);
                }
            }
            if let Some(text) = area {
                let e = sql_editor(&text, String::new(), cx);
                first = Some(e.read(cx).focus.clone());
                if let Some(p) = self.db_mut(key) {
                    p.dialog_area = Some(Bound::new(e, text));
                }
            }
            match first {
                Some(f) => window.focus(&f),
                None => window.focus(&self.focus),
            }
            return;
        }
        // Typed in: the dialog follows.
        let p = self.db_mut(key).unwrap();
        if let Some(d) = &mut p.core.dialog {
            for (name, value, _) in dialog_strings(d) {
                if let Some(b) = p.dialog.get_mut(&name) {
                    b.sync(value, cx);
                }
            }
            if let (Dialog::Cell { text, .. }, Some(b)) = (d, &mut p.dialog_area) {
                b.sync(text, cx);
            }
        }
        if let Some(ObjectDialog::Run { values, .. }) = &mut p.core.object_dialog {
            for (i, (v, _)) in values.iter_mut().enumerate() {
                if let Some(b) = p.dialog.get_mut(&format!("v{i}")) {
                    b.sync(v, cx);
                }
            }
        }
    }

    pub(super) fn db_dialog_done(&mut self, key: u64, ok: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.db_do(key, cx, |p, t| p.core.dialog_done(ok, t));
        window.focus(&self.focus);
    }

    fn db_field(&mut self, key: u64, name: &str) -> Option<gpui::Entity<Field>> {
        self.db_mut(key)?.dialog.get(name).map(|b| b.e.clone())
    }

    /// The dialog open, over the view.
    pub(super) fn db_dialog(&mut self, key: u64, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.db_mut(key)?;
        let dialect = p.core.dialect;
        let dialog = p.core.dialog.clone()?;
        let preview = p.core.dialog_sql();
        let table = p.core.table.clone().unwrap_or_default();
        let databases: Vec<String> = p.core.databases.iter().filter(|d| !p.core.is_system_db(&d.name)).map(|d| d.name.clone()).collect();
        let picker = p.picker.clone();
        let area = p.dialog_area.as_ref().map(|b| b.e.clone());
        let theme = cx.global::<crate::ui::Look>().theme.clone();
        let warn = colors::hsla(theme.ansi[3]);
        let title = |text: String| div().text_size(px(17.)).font_weight(FontWeight::BOLD).child(text);
        let muted = |text: &str| div().text_size(px(12.5)).text_color(g.muted).child(text.to_owned());
        let hint = |text: &str| div().pl(px(24.)).text_size(px(11.5)).text_color(g.muted).child(text.to_owned());
        let wide = matches!(dialog, Dialog::NewTable { .. } | Dialog::Cell { .. } | Dialog::Insert(_) | Dialog::Review(_));
        let mut body = div().flex().flex_col().gap(px(10.));
        match &dialog {
            Dialog::NewTable { db: d, columns, .. } => {
                body = body.child(title(format!("{}  ·  {d}", t.db_new_table))).child(field_box(g, self.db_field(key, "name")?).font_family(crate::ui::pane::mono_font()));
                let auto = if dialect.mssql() { "IDENTITY" } else { "A_I" };
                let heads = [t.db_col_name, t.db_col_type, "NULL", t.db_col_default, t.db_primary, auto, ""];
                let widths = [150., 150., 40., 110., 60., 60., 30.];
                let mut grid = div().id("db-new-table").max_h(px(300.)).overflow_y_scroll().flex().flex_col().gap(px(6.)).child(div().flex().gap(px(8.)).children(heads.iter().zip(widths).map(|(h, w)| div().w(px(w)).text_size(px(11.5)).text_color(g.muted).child(h.to_string()))));
                for (i, c) in columns.iter().enumerate() {
                    let flag = |id: String, on: bool, w: f32, f: fn(&mut NewColumn), cx: &mut Context<Self>| {
                        div().id(SharedString::from(id)).w(px(w)).flex().justify_center().cursor_pointer().child(checkbox(g, on, false)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.db_do(key, cx, |p, _| {
                                if let Some(Dialog::NewTable { columns, .. }) = &mut p.core.dialog
                                    && let Some(c) = columns.get_mut(i)
                                {
                                    f(c);
                                }
                            })
                        }))
                    };
                    let types = self.db_type_button(key, format!("type{i}"), g, cx);
                    grid = grid.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(field_box(g, self.db_field(key, &format!("c{i}name"))?).w(px(150.)).font_family(crate::ui::pane::mono_font()))
                            .child(div().w(px(150.)).flex().gap(px(2.)).child(field_box(g, self.db_field(key, &format!("c{i}kind"))?).flex_1().font_family(crate::ui::pane::mono_font())).child(types))
                            .child(flag(format!("db-nt-null-{i}"), c.nullable, 40., |c| c.nullable = !c.nullable, cx))
                            .child(field_box(g, self.db_field(key, &format!("c{i}default"))?).w(px(110.)).font_family(crate::ui::pane::mono_font()))
                            .child(flag(format!("db-nt-pk-{i}"), c.primary, 60., |c| c.primary = !c.primary, cx))
                            .child(flag(format!("db-nt-ai-{i}"), c.auto, 60., |c| c.auto = !c.auto, cx))
                            .child(chip(g, SharedString::from(format!("db-nt-x-{i}")), "✕").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.db_do(key, cx, |p, _| {
                                    if let Some(Dialog::NewTable { columns, .. }) = &mut p.core.dialog {
                                        if i < columns.len() {
                                            columns.remove(i);
                                        }
                                    }
                                })
                            }))),
                    );
                    if picker.as_deref() == Some(&format!("type{i}")) {
                        grid = grid.child(self.db_type_list(key, Some(i), g, cx));
                    }
                }
                body = body.child(grid).child(div().flex().child(chip(g, "db-nt-add", &format!("+  {}", t.db_add_column)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.db_do(key, cx, |p, _| {
                        let kind = if p.core.dialect.mssql() { "NVARCHAR(255)" } else { "VARCHAR(255)" };
                        if let Some(Dialog::NewTable { columns, .. }) = &mut p.core.dialog {
                            columns.push(NewColumn { name: String::new(), kind: kind.into(), nullable: true, default: String::new(), primary: false, auto: false });
                        }
                    })
                }))));
                if let Some(sql) = preview {
                    body = body.child(code_box(g, &sql, Some(160.), cx));
                }
            }
            Dialog::RenameTable { old, .. } => {
                body = body.child(title(format!("{}  ·  {old}", t.db_rename_table))).child(field_box(g, self.db_field(key, "name")?).font_family(crate::ui::pane::mono_font()));
            }
            Dialog::Insert(fields) => {
                body = body.child(title(format!("{}  ·  {table}", t.db_insert_row)));
                let mut list = div().id("db-insert").max_h(px(380.)).overflow_y_scroll().flex().flex_col().gap(px(8.));
                for (i, f) in fields.iter().enumerate() {
                    let mut modes = vec![(FieldMode::Value, t.db_value)];
                    if f.nullable {
                        modes.push((FieldMode::Null, "NULL"));
                    }
                    modes.push((FieldMode::Default, t.db_default_value));
                    let mut seg = div().flex().gap(px(2.));
                    for (mode, label) in modes {
                        seg = seg.child(super::dbpage::toggle_chip(g, SharedString::from(format!("db-ins-{i}-{label}")), label, f.mode == mode).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.db_do(key, cx, |p, _| {
                                if let Some(Dialog::Insert(fields)) = &mut p.core.dialog
                                    && let Some(f) = fields.get_mut(i)
                                {
                                    f.mode = mode;
                                }
                            })
                        })));
                    }
                    let field = self.db_field(key, &format!("f{i}"))?;
                    let value = f.mode == FieldMode::Value;
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(div().w(px(170.)).flex().flex_col().child(div().font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).child(f.name.clone())).child(div().text_size(px(11.)).text_color(g.muted).child(f.kind.clone())))
                            .child(seg)
                            // Typing in a field means giving a value.
                            .child(div().id(SharedString::from(format!("db-ins-f-{i}"))).flex_1().when(!value, |d| d.opacity(0.4)).child(field_box(g, field).font_family(crate::ui::pane::mono_font())).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.db_do(key, cx, |p, _| {
                                    if let Some(Dialog::Insert(fields)) = &mut p.core.dialog
                                        && let Some(f) = fields.get_mut(i)
                                    {
                                        f.mode = FieldMode::Value;
                                    }
                                })
                            }))),
                    );
                }
                body = body.child(list);
            }
            Dialog::Cell { column, .. } => {
                body = body.child(div().text_size(px(17.)).font_weight(FontWeight::BOLD).font_family(crate::ui::pane::mono_font()).child(column.clone())).child(div().h(px(380.)).p(px(6.)).rounded(px(8.)).bg(g.hover).children(area));
            }
            Dialog::NewUser { reveal, access, database, .. } => {
                body = body
                    .child(title(t.db_new_user.to_owned()))
                    .child(row(g, t.db_user, field_box(g, self.db_field(key, "user")?).w(px(280.)).into_any_element()))
                    .child(row(g, t.db_host, div().flex().flex_col().gap(px(4.)).child(field_box(g, self.db_field(key, "host")?).w(px(280.))).child(muted(t.db_user_host_hint)).into_any_element()))
                    .child(row(g, t.db_password, self.db_password(key, *reveal, g, cx)?))
                    .child(row(g, t.db_access, self.db_access(key, *access, database, &databases, picker.as_deref() == Some("db"), g, t, cx)));
            }
            Dialog::Password { user, host, reveal, .. } => {
                body = body.child(title(format!("{}  ·  {user}@{host}", t.db_change_password))).child(self.db_password(key, *reveal, g, cx)?);
            }
            Dialog::Grant { user, host, access, database } => {
                body = body.child(title(format!("{}  ·  {user}@{host}", t.db_add_grant))).child(self.db_access(key, *access, database, &databases, picker.as_deref() == Some("db"), g, t, cx));
                if let Some(sql) = preview {
                    body = body.child(div().font_family(crate::ui::pane::mono_font()).text_size(px(12.)).text_color(g.muted).child(sql));
                }
            }
            Dialog::Transfer { db, table, import, gzip, check_fk } => {
                let what = table.as_deref().or(db.as_deref()).unwrap_or_default();
                body = body.child(title(format!("{}  ·  {what}", if *import { t.db_import } else { t.db_export })));
                if !*import {
                    body = body.child(self.db_check(key, "db-gzip", t.db_gzip, *gzip, |d| if let Dialog::Transfer { gzip, .. } = d { *gzip = !*gzip }, g, cx)).child(hint(t.db_gzip_hint));
                }
                body = body.child(self.db_check(key, "db-fk", t.db_check_fk, *check_fk, |d| if let Dialog::Transfer { check_fk, .. } = d { *check_fk = !*check_fk }, g, cx)).child(hint(if *import { t.db_check_fk_import_hint } else { t.db_check_fk_export_hint }));
            }
            Dialog::NewDatabase { .. } => {
                body = body.child(title(t.db_new_database.to_owned())).child(field_box(g, self.db_field(key, "name")?));
                if !dialect.mssql() {
                    body = body.child(div().text_size(px(11.5)).text_color(g.muted).child("utf8mb4 · utf8mb4_unicode_ci"));
                }
            }
            Dialog::Column(c) => {
                body = body.child(title(if c.original.is_some() { t.db_edit_column } else { t.db_add_column }.to_owned()));
                body = body.child(row(g, t.db_col_name, field_box(g, self.db_field(key, "name")?).w(px(280.)).font_family(crate::ui::pane::mono_font()).into_any_element()));
                let types = self.db_type_button(key, "type".into(), g, cx);
                body = body.child(row(g, t.db_col_type, div().flex().gap(px(4.)).child(field_box(g, self.db_field(key, "kind")?).w(px(200.)).font_family(crate::ui::pane::mono_font())).child(types).into_any_element()));
                if picker.as_deref() == Some("type") {
                    body = body.child(self.db_type_list(key, None, g, cx));
                }
                body = body.child(row(g, t.db_col_null, self.db_check(key, "db-col-null", t.db_nullable, c.nullable, |d| if let Dialog::Column(c) = d { c.nullable = !c.nullable }, g, cx)));
                // SQL Server keeps a column's default and comment apart: only set when it is added.
                let fixed = dialect.mssql() && c.original.is_some();
                if !fixed {
                    let on = !(c.default_null && c.nullable);
                    body = body.child(row(
                        g,
                        t.db_col_default,
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(div().w(px(160.)).when(!on, |d| d.opacity(0.4)).child(field_box(g, self.db_field(key, "default")?).font_family(crate::ui::pane::mono_font())))
                            .when(c.nullable, |d| d.child(self.db_check(key, "db-col-dnull", "NULL", c.default_null, |d| if let Dialog::Column(c) = d { c.default_null = !c.default_null }, g, cx)))
                            .when(on, |d| d.child(div().id("db-col-expr-tip").tooltip(super::tree::tooltip(t.db_expression_hint)).child(self.db_check(key, "db-col-expr", t.db_expression, c.default_expr, |d| if let Dialog::Column(c) = d { c.default_expr = !c.default_expr }, g, cx))))
                            .into_any_element(),
                    ));
                }
                if !dialect.mssql() {
                    body = body.child(row(g, t.db_col_comment, field_box(g, self.db_field(key, "comment")?).w(px(280.)).into_any_element()));
                }
                if textual(&c.kind) && !c.collation.is_empty() {
                    body = body.child(row(g, t.db_col_collation, div().font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).text_color(g.muted).child(c.collation.clone()).into_any_element()));
                }
                if c.generated() {
                    body = body.child(div().text_size(px(12.5)).text_color(warn).child(t.db_generated_column));
                }
                if let Some(sql) = preview {
                    body = body.child(code_box(g, &sql, Some(140.), cx));
                }
                if c.original.is_some() {
                    body = body.child(div().flex().child(chip(g, "db-col-drop", &format!("🗑  {}", t.db_drop_column)).text_color(colors::danger()).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, t| p.core.drop_column(t))))));
                }
            }
            Dialog::Review(change) => {
                body = body.child(title(t.db_review_title.to_owned())).child(muted(t.db_review_hint)).child(code_box(g, &crate::dbview::history::format(&change.sql), Some(320.), cx));
            }
            Dialog::Confirm { sql, reason, fk, .. } => {
                body = body.child(div().text_size(px(18.)).font_weight(FontWeight::BOLD).text_color(colors::danger()).child(t.guard_title)).child(code_box(g, &crate::dbview::history::format(sql), Some(320.), cx));
                if !reason.is_empty() {
                    body = body.child(div().text_size(px(13.)).child(reason.clone()));
                }
                if let Some(check) = fk {
                    body = body.child(self.db_check(key, "db-confirm-fk", t.db_check_fk, *check, |d| if let Dialog::Confirm { fk: Some(c), .. } = d { *c = !*c }, g, cx)).child(hint(t.db_check_fk_drop_hint));
                }
            }
        }
        let (label, danger) = match &dialog {
            Dialog::NewDatabase { .. } | Dialog::NewTable { .. } | Dialog::NewUser { .. } => (t.db_create, false),
            Dialog::Insert(_) => (t.db_insert, false),
            Dialog::Grant { .. } => (t.db_grant, false),
            Dialog::Column(_) | Dialog::RenameTable { .. } | Dialog::Cell { .. } | Dialog::Password { .. } => (t.save, false),
            Dialog::Confirm { .. } => (t.guard_run, true),
            Dialog::Transfer { .. } => (t.db_choose_file, false),
            Dialog::Review(_) => (t.db_run, false),
        };
        let buttons = div()
            .flex()
            .justify_end()
            .gap(px(8.))
            .pt(px(6.))
            .child(chip(g, "db-dialog-cancel", t.cancel).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.db_dialog_done(key, false, window, cx))))
            .child(main_button(g, "db-dialog-ok", label, danger).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.db_dialog_done(key, true, window, cx))));
        Some(veil(g, "db-dialog", if wide { 680. } else { 460. }, body.child(buttons).into_any_element(), cx.listener(move |this, _, window, cx| this.db_dialog_done(key, false, window, cx))))
    }

    /// A tick box with its label, flipping something of the dialog.
    #[allow(clippy::too_many_arguments)]
    fn db_check(&mut self, key: u64, id: &'static str, label: &str, on: bool, flip: fn(&mut Dialog), g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .text_size(px(13.))
            .child(checkbox(g, on, false))
            .child(label.to_owned())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.db_do(key, cx, |p, _| {
                    if let Some(d) = &mut p.core.dialog {
                        flip(d);
                    }
                })
            }))
            .into_any_element()
    }

    /// The password field, with an eye to show it.
    fn db_password(&mut self, key: u64, reveal: bool, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let field = self.db_field(key, "password")?;
        let f = field.clone();
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(field_box(g, field).w(px(240.)))
                .child(super::dbpage::icon_button(g, "db-reveal", if reveal { "eye-off" } else { "eye" }, "").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    f.update(cx, |f, cx| f.set_secret(reveal, cx));
                    this.db_do(key, cx, |p, _| match &mut p.core.dialog {
                        Some(Dialog::NewUser { reveal, .. } | Dialog::Password { reveal, .. }) => *reveal = !*reveal,
                        _ => {}
                    });
                })))
                .into_any_element(),
        )
    }

    /// What an account may do, and on which database (empty: all).
    #[allow(clippy::too_many_arguments)]
    fn db_access(&mut self, key: u64, access: Access, database: &str, databases: &[String], open: bool, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> AnyElement {
        let label = |a: Access| match a {
            Access::Nothing => t.db_access_none,
            Access::Read => t.db_access_read,
            Access::Write => t.db_access_write,
            Access::All => t.db_access_all,
        };
        let set = |p: &mut super::dbpage::DbPage, a: Option<Access>, d: Option<String>| match &mut p.core.dialog {
            Some(Dialog::NewUser { access, database, .. } | Dialog::Grant { access, database, .. }) => {
                if let Some(a) = a {
                    *access = a;
                }
                if let Some(d) = d {
                    *database = d;
                }
            }
            _ => {}
        };
        let mut seg = div().flex().flex_wrap().gap(px(4.));
        for a in [Access::Nothing, Access::Read, Access::Write, Access::All] {
            seg = seg.child(super::dbpage::toggle_chip(g, SharedString::from(format!("db-access-{}", label(a))), label(a), access == a).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| set(p, Some(a), None)))));
        }
        let mut out = div().flex().flex_col().gap(px(6.)).child(seg);
        if access != Access::Nothing {
            let shown = if database.is_empty() { t.db_all_databases.to_owned() } else { database.to_owned() };
            out = out.child(chip(g, "db-access-db", &format!("{shown}  ▾")).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.picker = if p.picker.as_deref() == Some("db") { None } else { Some("db".into()) }))));
            if open {
                let mut list = div().id("db-access-list").max_h(px(160.)).overflow_y_scroll().p(px(4.)).rounded(px(8.)).border_1().border_color(g.edge).flex().flex_col();
                for (i, name) in std::iter::once(String::new()).chain(databases.iter().cloned()).enumerate() {
                    let text = if name.is_empty() { t.db_all_databases.to_owned() } else { name.clone() };
                    let on = name == database;
                    list = list.child(
                        div()
                            .id(("db-access-db", i))
                            .px(px(8.))
                            .py(px(3.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .text_size(px(12.5))
                            .when(on, |d| d.bg(g.picked))
                            .hover(|s| s.bg(g.hover))
                            .child(text)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                let name = name.clone();
                                this.db_do(key, cx, |p, _| {
                                    set(p, None, Some(name));
                                    p.picker = None;
                                })
                            })),
                    );
                }
                out = out.child(list);
            }
        }
        out.into_any_element()
    }

    /// The button that opens the list of column types (`name`: which list).
    fn db_type_button(&mut self, key: u64, name: String, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        super::dbpage::drop_chip(g, SharedString::from(format!("db-types-{name}")))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let name = name.clone();
                this.db_do(key, cx, |p, _| p.picker = if p.picker.as_deref() == Some(name.as_str()) { None } else { Some(name) })
            }))
            .into_any_element()
    }

    /// The column types offered (`column`: of a new table's column, else the column dialog's).
    fn db_type_list(&mut self, key: u64, column: Option<usize>, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let dialect = self.db_mut(key).map(|p| p.core.dialect);
        let types = dialect.map(column_types).unwrap_or(&[]);
        let mut list = div().flex().flex_wrap().gap(px(4.)).p(px(6.)).rounded(px(8.)).border_1().border_color(g.edge);
        for kind in types {
            list = list.child(chip(g, SharedString::from(format!("db-type-{column:?}-{kind}")), kind).font_family(crate::ui::pane::mono_font()).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.db_do(key, cx, |p, _| {
                    match (&mut p.core.dialog, column) {
                        (Some(Dialog::NewTable { columns, .. }), Some(i)) => {
                            if let Some(c) = columns.get_mut(i) {
                                c.kind = (*kind).to_owned();
                            }
                        }
                        (Some(Dialog::Column(c)), None) => c.kind = (*kind).to_owned(),
                        _ => {}
                    }
                    p.picker = None;
                })
            })));
        }
        list.into_any_element()
    }

    /// The windows of the procedures' pages: a routine run, changes given up.
    pub(super) fn db_object_dialog(&mut self, key: u64, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.db_mut(key)?;
        let dialect = p.core.dialect;
        fn done(key: u64, go: bool, to_tab: bool, cx: &mut Context<Shell>) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
            cx.listener(move |this: &mut Shell, _: &ClickEvent, window: &mut Window, cx: &mut Context<Shell>| {
                this.db_do(key, cx, |p, _| p.core.object_dialog_done(go, to_tab));
                window.focus(&this.focus);
            })
        }
        let body = match p.core.object_dialog.as_ref()? {
            ObjectDialog::Run { db, routine, values } => {
                let (db, routine, values) = (db.clone(), routine.clone(), values.clone());
                let mut body = div().flex().flex_col().gap(px(10.)).child(div().text_size(px(17.)).font_weight(FontWeight::BOLD).child(t.db_run_title.replace("{name}", &routine.name)));
                if routine.params.is_empty() {
                    body = body.child(div().text_size(px(12.5)).text_color(g.muted).child(t.db_no_params));
                }
                for (i, (param, (_, null))) in routine.params.iter().zip(values.iter()).enumerate() {
                    let mut line = div().flex().items_center().gap(px(10.)).child(div().w(px(120.)).font_family(crate::ui::pane::mono_font()).child(param.name.clone())).child(div().w(px(130.)).font_family(crate::ui::pane::mono_font()).text_size(px(11.5)).text_color(g.muted).child(format!("{} {}", param.mode, param.kind).trim().to_owned()));
                    // OUT only: read back, nothing to give.
                    if param.mode == "OUT" && !dialect.mssql() {
                        line = line.child(div().text_size(px(12.)).text_color(g.muted).child(t.db_run_output));
                    } else {
                        let field = self.db_field(key, &format!("v{i}"))?;
                        let null = *null;
                        line = line.child(div().w(px(220.)).when(null, |d| d.opacity(0.4)).child(field_box(g, field).font_family(crate::ui::pane::mono_font()))).child(
                            div()
                                .id(("db-run-null", i))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .cursor_pointer()
                                .child(checkbox(g, null, false))
                                .child("NULL")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.db_do(key, cx, |p, _| {
                                        if let Some(ObjectDialog::Run { values, .. }) = &mut p.core.object_dialog
                                            && let Some(v) = values.get_mut(i)
                                        {
                                            v.1 = !v.1;
                                        }
                                    })
                                })),
                        );
                    }
                    body = body.child(line);
                }
                body.child(code_box(g, &crate::dbview::history::format(&crate::dbview::objects::run_sql(dialect, &db, &routine, &values)), Some(200.), cx)).child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(chip(g, "db-run-cancel", t.cancel).on_click(done(key, false, false, cx)))
                        .child(chip(g, "db-run-tab", t.db_open_in_sql).on_click(done(key, true, true, cx)))
                        .child(main_button(g, "db-run-go", &format!("▶  {}", t.db_run), false).on_click(done(key, true, false, cx))),
                )
            }
            ObjectDialog::Discard(_) => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_size(px(17.)).font_weight(FontWeight::BOLD).child(t.db_discard_title))
                .child(div().text_size(px(13.)).text_color(g.muted).child(t.db_discard_text))
                .child(div().flex().justify_end().gap(px(8.)).child(chip(g, "db-discard-cancel", t.cancel).on_click(done(key, false, false, cx))).child(main_button(g, "db-discard-go", t.db_discard, true).on_click(done(key, true, false, cx)))),
        };
        let wide = matches!(self.db_mut(key)?.core.object_dialog, Some(ObjectDialog::Run { .. }));
        Some(veil(
            g,
            "db-object-dialog",
            if wide { 580. } else { 440. },
            body.into_any_element(),
            cx.listener(move |this, _, window, cx| {
                this.db_do(key, cx, |p, _| p.core.object_dialog_done(false, false));
                window.focus(&this.focus);
            }),
        ))
    }
}

/// A line of a dialog: its label, then what is set.
fn row(g: &Glass, label: &str, value: AnyElement) -> gpui::Div {
    div().flex().items_center().gap(px(14.)).child(div().w(px(110.)).flex_none().text_size(px(12.5)).text_color(g.muted).child(label.to_owned())).child(div().flex_1().min_w_0().child(value))
}

fn main_button(g: &Glass, id: &'static str, label: &str, danger: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(18.))
        .py(px(8.))
        .rounded_full()
        .cursor_pointer()
        .font_weight(FontWeight::SEMIBOLD)
        .bg(if danger { colors::danger() } else { g.accent })
        .text_color(if danger { gpui::white() } else { g.on_accent })
        .child(label.to_owned())
}

/// The dialog over a veil that dims the view (a click on it: closed).
fn veil(g: &Glass, id: &'static str, width: f32, body: AnyElement, close: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static) -> AnyElement {
    let panel = glass_panel(g)
        .id(SharedString::from(format!("{id}-panel")))
        .w(px(width))
        .max_h(gpui::relative(0.9))
        .overflow_y_scroll()
        .p(px(22.))
        .rounded(px(24.))
        .bg(with_alpha_hsla(g.panel, 0.97))
        .shadow(vec![BoxShadow { color: gpui::hsla(0., 0., 0., 0.45), offset: point(px(0.), px(24.)), blur_radius: px(60.), spread_radius: px(0.) }])
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(body);
    div().id(id).occlude().absolute().top_0().left_0().size_full().bg(gpui::hsla(0., 0., 0., 0.35)).flex().items_center().justify_center().on_mouse_down(gpui::MouseButton::Left, close).child(panel).into_any_element()
}
