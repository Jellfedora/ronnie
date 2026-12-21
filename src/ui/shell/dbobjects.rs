//! The pages of procedures, functions and triggers: their list, and the one open, as a form (name,
//! parameters, what it returns, its body, its options) or as its CREATE statement.

use gpui::{AnyElement, ClickEvent, Context, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, SharedString, Window, div, prelude::*, px};

use super::dbpage::{Bound, DbAct, ObjectAct, SqlField, accent_button, badge, checkbox, chip, code_box, field_box, loading, toggle_chip};
use super::panebar::{Entry, Menu, PaneAction};
use super::Shell;
use crate::db::ObjectKind;
use crate::dbview::form::{self, Form, FormParam};
use crate::dbview::objects::{Act, Group};
use crate::dbview::Status;
use crate::i18n::Strings;
use crate::ui::colors::{self, Glass};
use crate::ui::field::{Field, FieldEvent};

/// The strings of a form typed in fields, by name (with their hint).
fn form_strings(f: &mut Form) -> Vec<(String, &mut String)> {
    let mut out: Vec<(String, &mut String)> = vec![
        ("schema".into(), &mut f.schema),
        ("name".into(), &mut f.name),
        ("returns".into(), &mut f.returns),
        ("returns_size".into(), &mut f.returns_size),
        ("returns_options".into(), &mut f.returns_options),
        ("definer".into(), &mut f.definer),
        ("comment".into(), &mut f.comment),
        ("with".into(), &mut f.with),
    ];
    for (i, p) in f.params.iter_mut().enumerate() {
        out.push((format!("p{i}name"), &mut p.name));
        out.push((format!("p{i}kind"), &mut p.kind));
        out.push((format!("p{i}size"), &mut p.size));
        out.push((format!("p{i}options"), &mut p.options));
        out.push((format!("p{i}default"), &mut p.default));
    }
    out
}

fn form_hint(name: &str, t: &Strings) -> String {
    match name {
        "schema" => "dbo".into(),
        "returns_size" => t.db_form_size.into(),
        "definer" => t.db_form_definer_hint.into(),
        "with" => "EXECUTE AS OWNER, SCHEMABINDING…".into(),
        _ => String::new(),
    }
}

impl Shell {
    /// The fields of the form open made (again when it changes), and kept in step with it.
    pub(super) fn db_form_fields(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(p) = self.db_mut(key) else { return };
        let id = p.core.code.as_ref().filter(|c| !c.sql_mode).and_then(|c| c.form.as_ref().map(|f| format!("{}/{:?}/{:?}/{}/{}", c.db, c.kind, c.name, c.revision, f.params.len())));
        if id != p.form_for {
            p.form.clear();
            p.form_for = id.clone();
            if id.is_none() {
                return;
            }
            let focus = p.core.code.as_mut().map(|c| std::mem::take(&mut c.focus)).unwrap_or(false);
            let wanted: Vec<(String, String)> = match p.core.code.as_mut().and_then(|c| c.form.as_mut()) {
                Some(f) => form_strings(f).into_iter().map(|(k, v)| (k, v.clone())).collect(),
                None => Vec::new(),
            };
            for (name, text) in wanted {
                let hint = form_hint(&name, t);
                let field = cx.new(|cx| {
                    let mut f = Field::new(hint, cx);
                    f.set_text(text.clone(), cx);
                    f
                });
                let sub = cx.subscribe_in(&field, window, move |this, _, ev: &FieldEvent, window, _| {
                    if let FieldEvent::Cancel = ev {
                        window.focus(&this.focus);
                    }
                });
                if focus && name == "name" {
                    window.focus(&field.read(cx).focus.clone());
                }
                if let Some(p) = self.db_mut(key) {
                    p.form.insert(name, Bound::new(field, text));
                    p._subs.push(sub);
                }
            }
            return;
        }
        let p = self.db_mut(key).unwrap();
        if let Some(f) = p.core.code.as_mut().filter(|c| !c.sql_mode).and_then(|c| c.form.as_mut()) {
            for (name, value) in form_strings(f) {
                if let Some(b) = p.form.get_mut(&name) {
                    b.sync(value, cx);
                }
            }
        }
    }

    fn db_form_field(&mut self, key: u64, name: &str) -> Option<gpui::Entity<Field>> {
        self.db_mut(key)?.form.get(name).map(|b| b.e.clone())
    }

    /// Does `f` with the form open, then draws again.
    fn db_form_do(&mut self, key: u64, cx: &mut Context<Self>, f: impl FnOnce(&mut Form, &mut Option<String>)) {
        self.db_do(key, cx, |p, _| {
            if let Some(form) = p.core.code.as_mut().and_then(|c| c.form.as_mut()) {
                f(form, &mut p.picker);
            }
        });
    }

    /// Procedures and functions, or triggers (of the table shown, if any): the list, and the one open.
    pub(super) fn db_objects_page(&mut self, key: u64, group: Group, g: &Glass, t: &'static Strings, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let _ = window;
        let p = self.db_mut(key)?;
        let d = p.core.db.clone()?;
        let mssql = p.core.dialect.mssql();
        let ready = matches!(p.core.status, Status::Ready(_));
        let items = p.core.object_items(group);
        let has_table = p.core.table.is_some();
        let filter = p.core.object_filter.to_lowercase();
        let open = p.core.code.as_ref().filter(|c| c.db == d).and_then(|c| c.name.clone().map(|n| (c.kind, n)));
        let shown = p.core.code_shown(group);
        let filter_field = p.fields.get("objects")?.e.clone();

        // The toolbar: how many, the filter, what can be added.
        let n = items.as_ref().map_or(0, Vec::len);
        let count = match group {
            Group::Routines => t.db_routines_count,
            Group::Triggers => t.db_triggers_count,
        };
        let new = |label: &str, id: &'static str, kind: ObjectKind, cx: &mut Context<Self>| accent_button(g, id, &format!("+  {label}")).when(!ready, |d| d.opacity(0.4)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, t| p.core.object_act(Act::New(kind), t))));
        let mut bar = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .flex_none()
            .child(div().text_size(px(12.5)).text_color(g.muted).child(count.replace("{n}", &n.to_string())))
            .child(field_box(g, filter_field).w(px(180.)))
            .child(div().flex_1())
            .child(super::dbpage::icon_button(g, "db-objects-reload", "refresh", t.files_refresh).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.reload_objects()))));
        bar = match group {
            Group::Routines => bar.child(new(t.db_new_procedure, "db-new-procedure", ObjectKind::Procedure, cx)).child(new(t.db_new_function, "db-new-function", ObjectKind::Function, cx)),
            Group::Triggers => bar.child(new(t.db_new_trigger, "db-new-trigger", ObjectKind::Trigger, cx)),
        };

        // The list.
        let mut list = div().id(SharedString::from(format!("db-objects-{}", group == Group::Routines))).w(px(230.)).flex_none().h_full().p(px(6.)).rounded(px(10.)).border_1().border_color(g.edge).bg(g.hover).overflow_y_scroll().flex().flex_col().gap(px(2.));
        match &items {
            None => list = list.child(loading(g)),
            Some(items) if items.is_empty() => {
                let empty = match group {
                    Group::Routines => t.db_no_routines,
                    Group::Triggers if has_table => t.db_no_table_triggers,
                    Group::Triggers => t.db_no_triggers,
                };
                list = list.child(div().p(px(8.)).text_size(px(12.5)).text_color(g.muted).child(empty));
            }
            Some(items) => {
                for (i, it) in items.iter().filter(|it| filter.is_empty() || it.name.to_lowercase().contains(&filter) || it.table.to_lowercase().contains(&filter)).enumerate() {
                    let selected = open.as_ref().is_some_and(|(k, n)| *k == it.kind && *n == it.name);
                    let sub = if it.off { format!("{}  ·  {}", t.db_trigger_off, it.sub) } else { it.sub.clone() };
                    let (kind, name, table, off) = (it.kind, it.name.clone(), it.table.clone(), it.off);
                    let (n1, n2) = (name.clone(), name.clone());
                    list = list.child(
                        div()
                            .id(("db-object", i))
                            .h(px(42.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .when(selected, |d| d.bg(g.picked).border_l_2().border_color(g.accent))
                            .when(!selected, |d| d.hover(|s| s.bg(g.hover)))
                            .when(off, |d| d.opacity(0.5))
                            .child(badge(g, kind, 18., cx))
                            .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_size(px(13.)).truncate().child(name.clone())).child(div().font_family(crate::ui::pane::mono_font()).text_size(px(11.)).text_color(g.muted).truncate().child(sub)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                let name = n1.clone();
                                this.db_do(key, cx, |p, t| p.core.object_act(Act::Open(kind, name), t))
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                    let mut entries = vec![Entry::item_owned(t.edit.to_owned(), PaneAction::Db(DbAct::Object(key, ObjectAct::Open(kind, n2.clone()))))];
                                    if kind != ObjectKind::Trigger {
                                        entries.push(Entry::item_owned(format!("▶  {}", t.db_run_routine), PaneAction::Db(DbAct::Object(key, ObjectAct::Run(n2.clone())))));
                                    }
                                    if mssql && kind == ObjectKind::Trigger {
                                        let label = if off { t.db_trigger_enable } else { t.db_trigger_disable };
                                        entries.push(Entry::item_owned(label.to_owned(), PaneAction::Db(DbAct::Object(key, ObjectAct::Enable(n2.clone(), table.clone(), off)))));
                                    }
                                    entries.push(Entry::Separator);
                                    entries.push(Entry::item_owned(t.delete.to_owned(), PaneAction::Db(DbAct::Object(key, ObjectAct::Drop(kind, n2.clone())))));
                                    this.menu = Some(Menu::new(ev.position, entries));
                                    cx.notify();
                                }),
                            ),
                    );
                }
            }
        }

        // The one open.
        let right = if shown {
            self.db_code_view(key, g, t, cx)?
        } else {
            div().size_full().flex().items_center().justify_center().text_size(px(13.)).text_color(g.muted).child(t.db_pick_object).into_any_element()
        };
        Some(
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .capture_key_down(cx.listener(move |this, ev: &KeyDownEvent, _, cx| {
                    let k = &ev.keystroke;
                    let command = if cfg!(target_os = "macos") { k.modifiers.platform } else { k.modifiers.control };
                    if command && k.key == "s" && shown {
                        cx.stop_propagation();
                        this.db_do(key, cx, |p, t| p.core.object_act(Act::Save, t));
                    }
                }))
                .child(bar)
                .child(div().flex_1().min_h_0().flex().gap(px(14.)).child(list).child(div().flex_1().min_w_0().h_full().flex().flex_col().child(right)))
                .into_any_element(),
        )
    }

    /// The editor of the code open: its name and what it is, its buttons, the code or the form.
    fn db_code_view(&mut self, key: u64, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.global::<crate::ui::Look>().theme.clone();
        let warn = colors::hsla(theme.ansi[3]);
        let p = self.db_mut(key)?;
        let ready = matches!(p.core.status, Status::Ready(_));
        let mssql = p.core.dialect.mssql();
        let (routine, trigger, meta) = p.core.code_meta(t);
        let title = p.core.code_title(t);
        let c = p.core.code.as_ref()?;
        let (dirty, saving, fresh, unreadable, kind, is_loading) = (c.dirty(), c.saving, c.name.is_none(), c.unreadable(), c.shown_kind(), c.loading);
        let (sql_mode, can_form) = (c.sql_mode || c.form.is_none(), !c.loading && !unreadable);
        let ready_form = c.sql_mode || c.form.as_ref().is_none_or(Form::ready);
        let editor = p.code.as_ref().map(|(_, b)| b.e.clone());

        let mut head = div().flex().flex_wrap().items_center().gap(px(8.)).flex_none().child(badge(g, kind, 20., cx)).child(div().text_size(px(16.)).font_weight(FontWeight::BOLD).child(title.clone()));
        if dirty && !fresh {
            head = head.child(div().text_size(px(11.5)).text_color(g.accent).child(format!("●  {}", t.db_code_modified)));
        }
        if saving {
            head = head.child("⏳");
        }
        if can_form {
            for (label, sql) in [(t.db_mode_form, false), (t.db_mode_sql, true)] {
                head = head.child(toggle_chip(g, SharedString::from(format!("db-code-mode-{sql}")), label, sql_mode == sql).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if sql_mode != sql {
                        this.db_do(key, cx, |p, t| p.core.object_act(Act::Mode(sql), t));
                    }
                })));
            }
        }
        head = head.child(div().flex_1().min_w(px(8.)));
        let save_key = if cfg!(target_os = "macos") { "⌘ S" } else { "Ctrl+S" };
        let can_save = ready && dirty && !saving && !unreadable && ready_form;
        head = head.child(accent_button(g, "db-code-save", &format!("{}   {save_key}", t.save)).when(!can_save, |d| d.opacity(0.4)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            if can_save {
                this.db_do(key, cx, |p, t| p.core.object_act(Act::Save, t));
            }
        })));
        if dirty && !fresh {
            head = head.child(chip(g, "db-code-revert", t.db_revert).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, t| p.core.object_act(Act::Revert, t)))));
        }
        if let Some(r) = &routine {
            let name = r.name.clone();
            let run = chip(g, "db-code-run", &format!("▶  {}", t.db_run_routine)).when(!ready, |d| d.opacity(0.4));
            let run = if dirty { run.tooltip(super::tree::tooltip(t.db_run_saved_hint)) } else { run };
            head = head.child(run.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let name = name.clone();
                this.db_do(key, cx, |p, t| p.core.object_act(Act::Run(name), t))
            })));
        }
        if let Some(x) = trigger.as_ref().filter(|_| mssql) {
            let label = if x.enabled { t.db_trigger_disable } else { t.db_trigger_enable };
            let (name, table, on) = (x.name.clone(), x.table.clone(), !x.enabled);
            head = head.child(chip(g, "db-code-enable", label).when(!ready, |d| d.opacity(0.4)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let (name, table) = (name.clone(), table.clone());
                this.db_do(key, cx, |p, t| p.core.object_act(Act::Enable(name, table, on), t))
            })));
        }
        head = head.child(super::dbpage::icon_button(g, "db-code-more", "more", "").on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                let entries = vec![
                    Entry::item_owned(t.db_copy.to_owned(), PaneAction::Db(DbAct::Object(key, ObjectAct::Copy))),
                    Entry::item_owned(t.db_open_in_sql.to_owned(), PaneAction::Db(DbAct::Object(key, ObjectAct::ToSql))),
                    Entry::item_owned(t.db_duplicate.to_owned(), PaneAction::Db(DbAct::Object(key, ObjectAct::Duplicate))),
                ];
                this.menu = Some(Menu::new(ev.position, entries));
                cx.notify();
            }),
        ));
        if !fresh {
            let name = title.clone();
            head = head.child(super::dbpage::icon_button(g, "db-code-drop", "trash", t.delete).text_color(colors::danger()).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let name = name.clone();
                this.db_do(key, cx, |p, t| p.core.object_act(Act::Drop(kind, name), t))
            })));
        }

        let mut out = div().size_full().flex().flex_col().gap(px(6.)).child(head);
        if !meta.is_empty() {
            out = out.child(div().text_size(px(12.)).text_color(g.muted).truncate().child(meta.join("  ·  ")));
        }
        if unreadable {
            out = out.child(div().text_size(px(12.5)).text_color(warn).child(format!("⚠  {}", t.db_code_unreadable)));
        }
        if !sql_mode && can_form {
            return Some(out.child(self.db_form_view(key, g, t, cx)?).into_any_element());
        }
        let code = div()
            .flex_1()
            .min_h_0()
            .p(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(g.edge)
            .bg(g.hover)
            .when(saving || unreadable, |d| d.opacity(0.6))
            .capture_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                if this.db_sql_key(key, SqlField::Code, ev, window, cx) {
                    cx.stop_propagation();
                }
            }));
        let code = if is_loading { code.child(loading(g)) } else { code.children(editor) };
        Some(out.child(code).into_any_element())
    }

    /// The form of the code open: name, type, parameters, what it returns, its body, its options.
    fn db_form_view(&mut self, key: u64, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.db_mut(key)?;
        let dialect = p.core.dialect;
        let mssql = dialect.mssql();
        let c = p.core.code.as_ref()?;
        let f = c.form.clone()?;
        let saving = c.saving;
        let tables: Vec<String> = p.core.tables.get(&c.db).map(|ts| ts.iter().filter(|x| !x.view || mssql).map(|x| x.name.clone()).collect()).unwrap_or_default();
        let triggers: Vec<String> = p.core.triggers.get(&c.db).map(|ts| ts.iter().map(|x| x.name.clone()).filter(|x| *x != f.name).collect()).unwrap_or_default();
        let picker = p.picker.clone();
        let editor = p.code.as_ref().map(|(_, b)| b.e.clone());
        let types: &'static [&'static str] = if mssql { &form::MSSQL_TYPES } else { &form::MYSQL_TYPES };
        let mono = crate::ui::pane::mono_font();
        let label = |text: &str| div().w(px(120.)).flex_none().text_size(px(12.5)).text_color(g.muted).child(text.to_owned());
        let line = |name: &str, value: AnyElement| div().flex().items_center().gap(px(14.)).child(label(name)).child(value);

        let mut grid = div().flex().flex_col().gap(px(10.));
        // The name.
        let mut name_row = div().flex().items_center().gap(px(4.));
        if mssql {
            name_row = name_row.child(field_box(g, self.db_form_field(key, "schema")?).w(px(70.)).font_family(mono)).child(".");
        }
        name_row = name_row.child(field_box(g, self.db_form_field(key, "name")?).w(px(260.)).font_family(mono));
        grid = grid.child(line(t.db_trigger_name, name_row.into_any_element()));

        if f.kind == ObjectKind::Trigger {
            // Its table.
            let shown = if f.table.is_empty() { "—".to_owned() } else { f.table.clone() };
            let mut table = div().flex().flex_col().gap(px(4.)).child(div().flex().child(self.db_form_picker_button(key, "table", &shown, g, cx)));
            if picker.as_deref() == Some("table") {
                table = table.child(self.db_form_choices(key, "table", tables.iter().map(|x| (x.clone(), x.clone())).collect(), &f.table, |f, v| f.table = v, g, cx));
            }
            grid = grid.child(line(t.db_col_table, table.into_any_element()));
            // When it runs.
            let mut timing = div().flex().gap(px(4.));
            for w in if mssql { ["AFTER", "INSTEAD OF"] } else { ["BEFORE", "AFTER"] } {
                timing = timing.child(toggle_chip(g, SharedString::from(format!("db-form-timing-{w}")), w, f.timing == w).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_form_do(key, cx, |f, _| f.timing = w.to_owned()))));
            }
            grid = grid.child(line(t.db_trigger_timing, timing.into_any_element()));
            // On what (MySQL: one event per trigger).
            let mut events = div().flex().gap(px(4.));
            for (k, w) in form::EVENTS.into_iter().enumerate() {
                events = events.child(toggle_chip(g, SharedString::from(format!("db-form-event-{w}")), w, f.events[k]).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.db_form_do(key, cx, |f, _| {
                        if mssql {
                            f.events[k] = !f.events[k];
                        } else {
                            f.events = [false; 3];
                            f.events[k] = true;
                        }
                    })
                })));
            }
            grid = grid.child(line(t.db_trigger_event, events.into_any_element()));
            if !mssql {
                let mut order = div().flex().gap(px(4.));
                for (value, text) in [("", "—"), ("FOLLOWS", "FOLLOWS"), ("PRECEDES", "PRECEDES")] {
                    order = order.child(toggle_chip(g, SharedString::from(format!("db-form-order-{text}")), text, f.order == value).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_form_do(key, cx, |f, _| f.order = value.to_owned()))));
                }
                let mut col = div().flex().flex_col().gap(px(4.)).child(order);
                if !f.order.is_empty() {
                    let shown = if f.order_of.is_empty() { "—".to_owned() } else { f.order_of.clone() };
                    col = col.child(div().flex().child(self.db_form_picker_button(key, "order_of", &shown, g, cx)));
                    if picker.as_deref() == Some("order_of") {
                        col = col.child(self.db_form_choices(key, "order_of", triggers.iter().map(|x| (x.clone(), x.clone())).collect(), &f.order_of, |f, v| f.order_of = v, g, cx));
                    }
                }
                grid = grid.child(line(t.db_form_order, col.into_any_element()));
            }
        } else {
            // Procedure or function.
            let mut kinds = div().flex().gap(px(4.));
            for (k, w) in [(ObjectKind::Procedure, "PROCEDURE"), (ObjectKind::Function, "FUNCTION")] {
                kinds = kinds.child(toggle_chip(g, SharedString::from(format!("db-form-kind-{w}")), w, f.kind == k).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.db_form_do(key, cx, |f, _| {
                        f.kind = k;
                        if k == ObjectKind::Function && f.returns.is_empty() {
                            f.returns = "INT".into();
                        }
                    })
                })));
            }
            grid = grid.child(line(t.db_form_type, kinds.into_any_element()));
            // Its parameters.
            let function = f.kind == ObjectKind::Function;
            let count = f.params.len();
            let mut params = div().flex().flex_col().gap(px(6.));
            if count > 0 {
                let heads = [(if function { "" } else { t.db_form_mode }, 74.), (t.db_trigger_name, 130.), (t.db_col_type, 150.), (t.db_form_size, 70.), (if mssql { t.db_col_default } else { t.db_form_options }, 150.)];
                params = params.child(div().flex().gap(px(6.)).children(heads.iter().map(|(h, w)| div().w(px(*w)).text_size(px(11.5)).text_color(g.muted).child(h.to_string()))));
            }
            for (i, p) in f.params.iter().enumerate() {
                let mut row = div().flex().items_center().gap(px(6.));
                if function {
                    row = row.child(div().w(px(74.)));
                } else {
                    let modes: &'static [&'static str] = if mssql { &["IN", "OUT"] } else { &["IN", "OUT", "INOUT"] };
                    let mode = p.mode.clone();
                    row = row.child(div().w(px(74.)).flex().child(chip(g, SharedString::from(format!("db-form-mode-{i}")), &format!("{}  ▾", if mode.is_empty() { "IN" } else { &mode })).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        // Turned to the next mode.
                        this.db_form_do(key, cx, |f, _| {
                            if let Some(p) = f.params.get_mut(i) {
                                let at = modes.iter().position(|m| *m == p.mode).map_or(0, |k| (k + 1) % modes.len());
                                p.mode = modes[at].to_owned();
                            }
                        })
                    }))));
                }
                row = row
                    .child(field_box(g, self.db_form_field(key, &format!("p{i}name"))?).w(px(130.)).font_family(mono))
                    .child(div().w(px(150.)).flex().gap(px(2.)).child(field_box(g, self.db_form_field(key, &format!("p{i}kind"))?).flex_1().font_family(mono)).child(self.db_form_picker_button(key, &format!("p{i}kind"), "▾", g, cx)))
                    .child(field_box(g, self.db_form_field(key, &format!("p{i}size"))?).w(px(70.)).font_family(mono));
                if mssql {
                    row = row.child(field_box(g, self.db_form_field(key, &format!("p{i}default"))?).w(px(150.)).font_family(mono));
                } else {
                    row = row.child(div().w(px(150.)).flex().gap(px(2.)).child(field_box(g, self.db_form_field(key, &format!("p{i}options"))?).flex_1().font_family(mono)).child(self.db_form_picker_button(key, &format!("p{i}options"), "▾", g, cx)));
                }
                let arrow = |id: String, glyph: &'static str, on: bool, swap: usize, cx: &mut Context<Self>| {
                    div().id(SharedString::from(id)).px(px(5.)).rounded(px(4.)).text_color(g.muted).when(!on, |d| d.opacity(0.3)).when(on, |d| d.cursor_pointer().hover(|s| s.bg(g.hover))).child(glyph).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if on {
                            this.db_form_do(key, cx, |f, _| f.params.swap(swap - 1, swap));
                        }
                    }))
                };
                row = row
                    .child(arrow(format!("db-form-up-{i}"), "↑", i > 0, i.max(1), cx))
                    .child(arrow(format!("db-form-down-{i}"), "↓", i + 1 < count, i + 1, cx))
                    .child(div().id(("db-form-x", i)).px(px(5.)).rounded(px(4.)).cursor_pointer().text_color(colors::danger()).hover(|s| s.bg(g.hover)).tooltip(super::tree::tooltip(t.delete)).child("✕").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.db_form_do(key, cx, |f, _| {
                            if i < f.params.len() {
                                f.params.remove(i);
                            }
                        })
                    })));
                params = params.child(row);
                let kinds = format!("p{i}kind");
                let options = format!("p{i}options");
                if picker.as_deref() == Some(kinds.as_str()) {
                    params = params.child(self.db_form_choices(key, &kinds, types.iter().map(|k| (k.to_string(), k.to_string())).collect(), &p.kind, move |f, v| { if let Some(p) = f.params.get_mut(i) { p.kind = v } }, g, cx));
                }
                if picker.as_deref() == Some(options.as_str()) {
                    params = params.child(self.db_form_choices(key, &options, form::MYSQL_OPTIONS.iter().map(|o| (o.to_string(), if o.is_empty() { "—".into() } else { o.to_string() })).collect(), &p.options, move |f, v| { if let Some(p) = f.params.get_mut(i) { p.options = v } }, g, cx));
                }
            }
            params = params.child(div().flex().child(chip(g, "db-form-add-param", &format!("+  {}", t.db_form_add_param)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.db_form_do(key, cx, |f, _| {
                    let name = if mssql { "@" } else { "" };
                    f.params.push(FormParam { mode: "IN".into(), name: name.into(), kind: "INT".into(), ..Default::default() });
                })
            }))));
            grid = grid.child(div().flex().items_start().gap(px(14.)).child(label(t.db_form_params).pt(px(6.))).child(params));
            if function {
                let mut returns = div().flex().items_center().gap(px(4.)).child(field_box(g, self.db_form_field(key, "returns")?).w(px(130.)).font_family(mono)).child(self.db_form_picker_button(key, "returns", "▾", g, cx)).child(field_box(g, self.db_form_field(key, "returns_size")?).w(px(70.)).font_family(mono));
                if !mssql {
                    returns = returns.child(field_box(g, self.db_form_field(key, "returns_options")?).w(px(130.)).font_family(mono)).child(self.db_form_picker_button(key, "returns_options", "▾", g, cx));
                }
                let mut col = div().flex().flex_col().gap(px(4.)).child(returns);
                if picker.as_deref() == Some("returns") {
                    col = col.child(self.db_form_choices(key, "returns", types.iter().map(|k| (k.to_string(), k.to_string())).collect(), &f.returns, |f, v| f.returns = v, g, cx));
                }
                if picker.as_deref() == Some("returns_options") {
                    col = col.child(self.db_form_choices(key, "returns_options", form::MYSQL_OPTIONS.iter().map(|o| (o.to_string(), if o.is_empty() { "—".into() } else { o.to_string() })).collect(), &f.returns_options, |f, v| f.returns_options = v, g, cx));
                }
                grid = grid.child(line(t.db_form_returns, col.into_any_element()));
            }
        }

        // Its body.
        let body = div()
            .h(px(240.))
            .flex_none()
            .p(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(g.edge)
            .bg(g.hover)
            .capture_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                if this.db_sql_key(key, SqlField::Code, ev, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .children(editor);

        // Its options.
        let mut options = div().flex().flex_col().gap(px(10.));
        if mssql {
            options = options.child(line(t.db_form_with, field_box(g, self.db_form_field(key, "with")?).w(px(320.)).font_family(mono).into_any_element()));
        } else {
            options = options.child(line(t.db_form_definer, field_box(g, self.db_form_field(key, "definer")?).w(px(260.)).font_family(mono).into_any_element()));
            if f.kind != ObjectKind::Trigger {
                options = options.child(line(
                    t.db_form_deterministic,
                    div().id("db-form-deterministic").cursor_pointer().child(checkbox(g, f.deterministic, false)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_form_do(key, cx, |f, _| f.deterministic = !f.deterministic))).into_any_element(),
                ));
                let mut security = div().flex().gap(px(4.));
                for (value, text) in [("", "—"), ("DEFINER", "DEFINER"), ("INVOKER", "INVOKER")] {
                    security = security.child(toggle_chip(g, SharedString::from(format!("db-form-security-{text}")), text, f.security == value).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_form_do(key, cx, |f, _| f.security = value.to_owned()))));
                }
                options = options.child(line(t.db_form_security, security.into_any_element()));
                let mut access = div().flex().flex_wrap().gap(px(4.));
                for a in form::ACCESS {
                    access = access.child(toggle_chip(g, SharedString::from(format!("db-form-access-{a}")), if a.is_empty() { "—" } else { a }, f.access == a).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_form_do(key, cx, |f, _| f.access = a.to_owned()))));
                }
                options = options.child(line(t.db_form_access, access.into_any_element()));
                options = options.child(line(t.db_form_comment, field_box(g, self.db_form_field(key, "comment")?).w(px(360.)).into_any_element()));
            }
        }

        // What will be sent.
        let preview_open = picker.as_deref() == Some("preview");
        let preview = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().id("db-form-preview").flex().cursor_pointer().text_size(px(12.5)).text_color(g.muted).child(format!("{}  {}", if preview_open { "▾" } else { "▸" }, t.db_form_preview)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.db_do(key, cx, |p, _| p.picker = if p.picker.as_deref() == Some("preview") { None } else { Some("preview".into()) })
            })))
            .when(preview_open, |d| d.child(code_box(g, &f.sql(dialect), None, cx)));

        Some(
            div()
                .id("db-form")
                .flex_1()
                .min_h_0()
                .overflow_scroll()
                .when(saving, |d| d.opacity(0.6))
                .flex()
                .flex_col()
                .gap(px(10.))
                .pr(px(6.))
                .child(grid)
                .child(div().text_size(px(12.5)).text_color(g.muted).child(t.db_form_body))
                .child(body)
                .child(options)
                .child(preview)
                .child(div().h(px(10.)).flex_none())
                .into_any_element(),
        )
    }

    /// The button that opens a list of the form (`name`: which).
    fn db_form_picker_button(&mut self, key: u64, name: &str, label: &str, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let name = name.to_owned();
        let id = SharedString::from(format!("db-form-pick-{name}"));
        let button = if label == "▾" { super::dbpage::drop_chip(g, id) } else { chip(g, id, &format!("{label}  ▾")) };
        button
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let name = name.clone();
                this.db_do(key, cx, |p, _| p.picker = if p.picker.as_deref() == Some(name.as_str()) { None } else { Some(name) })
            }))
            .into_any_element()
    }

    /// A list of the form open: (value, shown), the one set marked; a click sets it.
    #[allow(clippy::too_many_arguments)]
    fn db_form_choices(&mut self, key: u64, name: &str, choices: Vec<(String, String)>, current: &str, set: impl Fn(&mut Form, String) + Clone + 'static, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().flex().flex_wrap().gap(px(4.)).p(px(6.)).max_w(px(560.)).rounded(px(8.)).border_1().border_color(g.edge);
        for (i, (value, shown)) in choices.into_iter().enumerate() {
            let on = value.eq_ignore_ascii_case(current);
            let set = set.clone();
            list = list.child(toggle_chip(g, SharedString::from(format!("db-form-choice-{name}-{i}")), &shown, on).font_family(crate::ui::pane::mono_font()).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let (value, set) = (value.clone(), set.clone());
                this.db_form_do(key, cx, move |f, picker| {
                    set(f, value);
                    *picker = None;
                })
            })));
        }
        list.into_any_element()
    }
}
