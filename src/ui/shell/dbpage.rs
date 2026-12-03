//! The database view of a database tab (phpMyAdmin style), drawn over `crate::dbview`: its bar (the
//! connection and its state), the databases and their tables on the left, the pages on the right
//! (a database's tables, a table's content and structure, SQL, accounts, procedures and triggers).
//! The view's strings are typed in fields bound to it (`Bound`); its menus go through the window's.

use std::collections::HashMap;
use std::time::Duration;

use gpui::{AnyElement, ClickEvent, Context, Entity, FontWeight, MouseButton, MouseDownEvent, ScrollHandle, SharedString, Subscription, Window, div, prelude::*, px};

use super::panebar::{Entry, Menu, PaneAction};
use super::{Shell, glass_panel, with_alpha_hsla};
use crate::db::{Cell, ObjectKind};
use crate::dbview::objects::Group;
use crate::dbview::{self, DbView, Page, Status};
use crate::i18n::Strings;
use crate::ui::Look;
use crate::ui::code::{CodeEditor, CodeEvent};
use crate::ui::colors::{self, Glass};
use crate::ui::field::{Field, FieldEvent};
use crate::ui::icons::icon;

/// A field of the window and the text it last had, kept in step with a string of the view: typed
/// in, it changes the string; the string changed by the view, the field shows it.
pub(super) struct Bound<T> {
    pub(super) e: Entity<T>,
    last: String,
}

impl<T> Bound<T> {
    pub(super) fn new(e: Entity<T>, last: String) -> Self {
        Self { e, last }
    }
}

impl Bound<Field> {
    pub(super) fn sync(&mut self, value: &mut String, cx: &mut gpui::App) {
        let now = self.e.read(cx).text().to_owned();
        if now != self.last {
            *value = now.clone();
            self.last = now;
        } else if *value != self.last {
            let v = value.clone();
            self.e.update(cx, |f, cx| f.set_text(v, cx));
            self.last = value.replace(['\n', '\r'], " ");
        }
    }
}

impl Bound<CodeEditor> {
    pub(super) fn sync(&mut self, value: &mut String, cx: &mut gpui::App) {
        let now = self.e.read(cx).text().to_owned();
        if now != self.last {
            *value = now.clone();
            self.last = now;
        } else if *value != self.last {
            let v = value.clone();
            self.e.update(cx, |e, cx| e.set_text(v, cx));
            self.last = value.clone();
        }
    }
}

/// Where the suggestions of a SQL field go.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum SqlField {
    /// Above a table's content.
    Table,
    /// A SQL tab (its id).
    Tab(u32),
    /// The code of a procedure, function or trigger (or its form's body).
    Code,
}

/// The suggestions shown under a SQL field.
pub(super) struct Suggest {
    pub(super) field: SqlField,
    pub(super) shown: crate::dbview::complete::Completion,
    pub(super) pick: usize,
    /// Picked with the arrows: Enter then takes it.
    pub(super) chosen: bool,
    /// Asked for with ⌃ Space (shown even with nothing typed).
    pub(super) forced: bool,
    /// The text and cursor they were made for.
    pub(super) made_for: (String, usize),
}

pub(super) struct DbPage {
    pub(super) key: u64,
    pub(super) core: Box<DbView>,
    /// Fields bound to the view's strings: the tree's filter, the searches, the lists' filters.
    pub(super) fields: HashMap<&'static str, Bound<Field>>,
    /// The SQL typed above a table, in each SQL tab, and the code open (by what it is).
    pub(super) table_sql: Option<Bound<CodeEditor>>,
    pub(super) sql: HashMap<u32, Bound<CodeEditor>>,
    pub(super) code: Option<(String, Bound<CodeEditor>)>,
    /// The fields of the dialog open (by name), its long text, and what they were made for.
    pub(super) dialog: HashMap<String, Bound<Field>>,
    pub(super) dialog_area: Option<Bound<CodeEditor>>,
    pub(super) dialog_for: Option<String>,
    /// The fields of the form of the code open, and what they were made for.
    pub(super) form: HashMap<String, Bound<Field>>,
    pub(super) form_for: Option<String>,
    /// The cell edited in place, and whether its field had the keyboard yet.
    pub(super) cell: Option<(Bound<Field>, bool)>,
    /// The history's list open: for which field, where.
    pub(super) history: Option<(SqlField, gpui::Point<gpui::Pixels>)>,
    pub(super) suggest: Option<Suggest>,
    /// A small list open in a dialog (a type, an access...), by name.
    pub(super) picker: Option<String>,
    pub(super) tree_scroll: ScrollHandle,
    pub(super) page_scroll: ScrollHandle,
    pub(super) _subs: Vec<Subscription>,
    /// Development: steps done once connected (RONNIE_GPUI_DB_OPEN), and when the last one was.
    pub(super) dev: (Vec<String>, std::time::Instant),
}

/// What the menus of the database view do.
#[derive(Clone)]
pub(super) enum DbAct {
    OpenDb(u64, String),
    NewTable(u64, String),
    NewObject(u64, String, Option<String>, ObjectKind),
    Export(u64, String, Option<String>),
    Import(u64, String),
    DropDb(u64, String),
    Content(u64, String, String),
    RenameTable(u64, String, String),
    ExportCsv(u64, String, String),
    Orphans(u64, String, String),
    Triggers(u64, String, String),
    Truncate(u64, String, String),
    DropTable(u64, String, String, bool),
    CellCopy(u64, usize, usize),
    CellEdit(u64, usize, usize, bool),
    CellNull(u64, usize, usize),
    Object(u64, ObjectAct),
    /// The menu of a SQL field's text.
    Edit(u64, SqlField, crate::ui::code::EditOp),
}

/// The menus of procedures, functions and triggers (see dbobjects.rs).
#[derive(Clone)]
pub(super) enum ObjectAct {
    Open(ObjectKind, String),
    Run(String),
    Enable(String, String, bool),
    Drop(ObjectKind, String),
    Copy,
    ToSql,
    Duplicate,
}

impl Shell {
    pub(super) fn db_mut(&mut self, key: u64) -> Option<&mut DbPage> {
        self.tabs.iter_mut().filter_map(|t| t.db_page.as_mut()).find(|p| p.key == key)
    }

    /// Does `f` with the database view `key` and the texts, then draws again.
    pub(super) fn db_do(&mut self, key: u64, cx: &mut Context<Self>, f: impl FnOnce(&mut DbPage, &'static Strings)) {
        let t = self.config.settings.language.strings();
        if let Some(p) = self.db_mut(key) {
            f(p, t);
        }
        cx.notify();
    }

    /// Shows the database view of tab `index` (connecting it the first time), or its terminal.
    pub(super) fn toggle_db(&mut self, index: usize, show: bool, window: &mut Window, cx: &mut Context<Self>) {
        if show {
            self.ensure_db_page(index, cx);
        }
        let Some(tab) = self.tabs.get_mut(index) else { return };
        tab.show_files = show;
        if show {
            tab.doc = None;
            tab.show_diff = false;
            window.focus(&self.focus);
        } else {
            self.focus_pane(window, cx);
        }
        cx.notify();
    }

    /// The view of database tab `index` made, connecting, the first time it shows.
    pub(super) fn ensure_db_page(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(id) = self.tabs.get(index).and_then(|t| t.db) else { return };
        let Some(conn) = self.config.databases.iter().find(|c| c.id == id).cloned() else { return };
        if self.tabs[index].db_page.is_none() {
            let host = conn.ssh.and_then(|id| self.config.ssh.iter().find(|h| h.id == id)).cloned();
            let password = conn.password_saved.then(|| crate::ssh::load_password(conn.id)).flatten();
            let tunnel = host.as_ref().map(|h| (h.tunnel_command(), h.name.clone()));
            let waker = cx.global::<crate::ui::Shared>().waker.clone();
            let core = Box::new(DbView::new(&waker, &conn, password, tunnel));
            self.files_keys += 1;
            let key = self.files_keys;
            self.tabs[index].db_page = Some(DbPage {
                key,
                core,
                fields: HashMap::new(),
                table_sql: None,
                sql: HashMap::new(),
                code: None,
                dialog: HashMap::new(),
                dialog_area: None,
                dialog_for: None,
                form: HashMap::new(),
                form_for: None,
                cell: None,
                history: None,
                suggest: None,
                picker: None,
                tree_scroll: ScrollHandle::new(),
                page_scroll: ScrollHandle::new(),
                _subs: Vec::new(),
                dev: (std::env::var("RONNIE_GPUI_DB_OPEN").map(|s| s.split(';').map(str::to_owned).collect()).unwrap_or_default(), std::time::Instant::now()),
            });
        }
    }

    /// Every frame: what the servers sent, the files and copies asked, the forwards' prompts.
    pub(super) fn poll_db(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let confirm = self.config.settings.db_confirm_changes;
        let mut prompts = Vec::new();
        let mut wanted = Vec::new();
        let mut copies = Vec::new();
        for tab in &mut self.tabs {
            let Some(page) = tab.db_page.as_mut() else { continue };
            page.core.poll();
            if cfg!(debug_assertions) {
                dev_steps(page);
            }
            page.core.confirm_changes = confirm;
            page.core.frame(t);
            if let Some(pid) = page.core.take_tunnel_pid()
                && let Some(conn) = tab.db.and_then(|id| self.config.databases.iter().find(|c| c.id == id))
                && let Some(host) = conn.ssh.and_then(|id| self.config.ssh.iter().find(|h| h.id == id))
            {
                prompts.push((pid, host.clone()));
            }
            if let Some(w) = page.core.wants_file.take() {
                wanted.push((page.key, w));
            }
            if let Some(text) = page.core.to_copy.take() {
                copies.push(text);
            }
        }
        let askpass = cx.global::<crate::ui::Shared>().askpass.clone();
        for (pid, host) in prompts {
            askpass.allow_interactive(pid, &host);
        }
        for text in copies {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
        for (key, w) in wanted {
            self.db_pick_file(key, w, window, cx);
        }
    }

    /// Asks the system for the file the view wants, then gives it back.
    fn db_pick_file(&mut self, key: u64, wanted: dbview::FileWanted, window: &mut Window, cx: &mut Context<Self>) {
        use dbview::FileWanted as W;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M").to_string();
        let name = match &wanted {
            W::Import(_) => None,
            W::Export { db, table } => Some(self.db_mut(key).map(|p| p.core.export_name(db, table.as_deref())).unwrap_or_default()),
            W::ExportCsv { table, .. } => Some(format!("{table}-{stamp}.csv")),
            W::SaveCsv(_) => Some(format!("resultat-{stamp}.csv")),
        };
        let Some(name) = name else {
            let rx = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
            cx.spawn_in(window, async move |this, cx| {
                let Ok(Ok(Some(paths))) = rx.await else { return };
                let Some(path) = paths.into_iter().next() else { return };
                let _ = this.update(cx, |this, cx| this.db_do(key, cx, |p, t| p.core.file_picked(wanted, path, t)));
            })
            .detach();
            return;
        };
        let dir = directories::UserDirs::new().and_then(|d| d.download_dir().map(|p| p.to_path_buf())).or_else(|| directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf())).unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            let _ = this.update(cx, |this, cx| this.db_do(key, cx, |p, t| p.core.file_picked(wanted, path, t)));
        })
        .detach();
    }

    /// What the menus of the database view asked.
    pub(super) fn db_action(&mut self, act: DbAct, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let key = match &act {
            DbAct::OpenDb(k, ..)
            | DbAct::NewTable(k, ..)
            | DbAct::NewObject(k, ..)
            | DbAct::Export(k, ..)
            | DbAct::Import(k, ..)
            | DbAct::DropDb(k, ..)
            | DbAct::Content(k, ..)
            | DbAct::RenameTable(k, ..)
            | DbAct::ExportCsv(k, ..)
            | DbAct::Orphans(k, ..)
            | DbAct::Triggers(k, ..)
            | DbAct::Truncate(k, ..)
            | DbAct::DropTable(k, ..)
            | DbAct::CellCopy(k, ..)
            | DbAct::CellEdit(k, ..)
            | DbAct::CellNull(k, ..)
            | DbAct::Object(k, ..)
            | DbAct::Edit(k, ..) => *k,
        };
        if let DbAct::Edit(_, field, op) = act {
            if let Some(editor) = self.db_field_editor(key, field) {
                window.focus(&editor.read(cx).focus.clone());
                editor.update(cx, |e, cx| e.edit_op(op, cx));
            }
            return;
        }
        let Some(p) = self.db_mut(key) else { return };
        let core = &mut p.core;
        match act {
            DbAct::Edit(..) => {}
            DbAct::OpenDb(_, d) => core.select_db(&d),
            DbAct::NewTable(_, d) => core.new_table_dialog(&d),
            DbAct::NewObject(_, d, tb, kind) => core.new_object_at(&d, tb, kind),
            DbAct::Export(_, d, tb) => core.export_dialog(d, tb),
            DbAct::Import(_, d) => core.import_dialog(d),
            DbAct::DropDb(_, d) => core.drop_database(&d, t),
            DbAct::Content(_, d, tb) => core.select_table(&d, &tb),
            DbAct::RenameTable(_, d, tb) => core.rename_table_dialog(d, tb),
            DbAct::ExportCsv(_, d, tb) => core.export_csv_wanted(d, tb),
            DbAct::Orphans(_, d, tb) => core.orphans(&d, &tb),
            DbAct::Triggers(_, d, tb) => core.open_page(&d, Some(&tb), Page::Triggers),
            DbAct::Truncate(_, d, tb) => core.truncate_table(&d, &tb, t),
            DbAct::DropTable(_, d, tb, view) => core.drop_table(&d, &tb, view, t),
            DbAct::CellCopy(_, r, c) => core.copy_cell(r, c),
            DbAct::CellEdit(_, r, c, w) => core.edit_cell(r, c, w),
            DbAct::CellNull(_, r, c) => core.set_null(r, c),
            DbAct::Object(_, a) => {
                use crate::dbview::objects::Act;
                match a {
                    ObjectAct::Open(kind, name) => core.object_act(Act::Open(kind, name), t),
                    ObjectAct::Run(name) => core.object_act(Act::Run(name), t),
                    ObjectAct::Enable(name, table, on) => core.object_act(Act::Enable(name, table, on), t),
                    ObjectAct::Drop(kind, name) => core.object_act(Act::Drop(kind, name), t),
                    ObjectAct::Copy => {
                        if let Some(c) = &core.code {
                            core.to_copy = Some(c.sql(core.dialect));
                        }
                    }
                    ObjectAct::ToSql => core.object_act(Act::ToSql, t),
                    ObjectAct::Duplicate => core.object_act(Act::Duplicate, t),
                }
            }
        }
        let _ = window;
        cx.notify();
    }

    /// The fields bound to the view's strings made (once), and kept in step.
    fn db_fields(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let names: [(&'static str, String); 5] = [
            ("filter", t.db_filter.to_owned()),
            ("tables", format!("🔍  {}", t.db_tables_search)),
            ("rows", format!("🔍  {}", t.db_search)),
            ("objects", t.db_filter.to_owned()),
            ("history", t.db_history_search.to_owned()),
        ];
        for (name, hint) in names {
            if self.db_mut(key).is_some_and(|p| p.fields.contains_key(name)) {
                continue;
            }
            let field = cx.new(|cx| Field::new(hint, cx));
            let sub = cx.subscribe_in(&field, window, move |this, _, ev: &FieldEvent, window, cx| this.db_field_event(key, name, ev, window, cx));
            if let Some(p) = self.db_mut(key) {
                p.fields.insert(name, Bound { e: field, last: String::new() });
                p._subs.push(sub);
            }
        }
        let Some(p) = self.db_mut(key) else { return };
        let core = &mut p.core;
        for (name, b) in p.fields.iter_mut() {
            let value = match *name {
                "filter" => &mut core.filter,
                "tables" => &mut core.table_search.1,
                "rows" => &mut core.search_typed,
                "objects" => &mut core.object_filter,
                _ => &mut core.history_filter,
            };
            b.sync(value, cx);
        }
    }

    /// Enter or Escape in a field of the view.
    fn db_field_event(&mut self, key: u64, name: &'static str, ev: &FieldEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.db_mut(key) else { return };
        match (name, ev) {
            // The first table found opened.
            ("tables", FieldEvent::Submit { .. }) => {
                let d = p.core.table_search.0.clone();
                let typed = p.fields.get("tables").map(|b| b.e.read(cx).text().trim().to_owned()).unwrap_or_default();
                if !typed.is_empty()
                    && let Some((shown, _)) = p.core.searched_tables(&d)
                    && let Some(first) = shown.first()
                {
                    let name = first.name.clone();
                    p.core.select_table(&d, &name);
                }
            }
            ("tables", FieldEvent::Cancel) => {
                if let Some(b) = p.fields.get_mut("tables") {
                    b.e.update(cx, |f, cx| f.set_text("", cx));
                }
            }
            // Searched in the table's columns.
            ("rows", FieldEvent::Submit { .. }) => {
                let text = p.fields.get("rows").map(|b| b.e.read(cx).text().trim().to_owned()).unwrap_or_default();
                p.core.search_rows(text);
            }
            ("rows", FieldEvent::Changed) => {
                // Emptied: the whole table again.
                let empty = p.fields.get("rows").is_some_and(|b| b.e.read(cx).text().is_empty());
                if empty && !p.core.search.is_empty() {
                    p.core.search_rows(String::new());
                }
            }
            (_, FieldEvent::Cancel) => window.focus(&self.focus),
            _ => {}
        }
        cx.notify();
    }

    /// The database view of the tab in front, when it shows.
    pub(super) fn db_view(&mut self, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let index = self.active;
        let tab = self.tabs.get(index)?;
        if !tab.show_files || tab.doc.is_some() || tab.show_diff || tab.db.is_none() {
            return None;
        }
        self.ensure_db_page(index, cx);
        let key = self.tabs.get(index)?.db_page.as_ref()?.key;
        let t = self.config.settings.language.strings();
        self.db_fields(key, window, cx);
        self.db_editors(key, window, cx);
        self.db_dialog_fields(key, window, cx);
        self.db_form_fields(key, window, cx);
        let bar = self.db_bar(key, index, g, t, cx)?;
        let tree = self.db_tree(key, g, t, cx)?;
        let page = self.db_page_view(key, g, t, window, cx)?;
        let body = div().flex_1().min_h_0().flex().child(tree).child(div().flex_1().min_w_0().h_full().px(px(20.)).py(px(14.)).flex().flex_col().child(page));
        let content = glass_panel(g).id("db-view").size_full().rounded(px(20.)).flex().flex_col().overflow_hidden().child(bar).child(body);
        let dialog = self.db_dialog(key, g, t, cx);
        let object_dialog = self.db_object_dialog(key, g, t, cx);
        let pop = self.db_popups(key, g, t, cx);
        Some(div().size_full().relative().child(content).children(pop).children(dialog).children(object_dialog).into_any_element())
    }

    /// The bar: the connection, its state, Ronnie's own server, accounts, refresh, the terminal.
    fn db_bar(&mut self, key: u64, index: usize, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Ronnie's own server behind it: started or stopped from here.
        let connected = self.db_mut(key).is_some_and(|p| p.core.ready());
        let local = self.tabs.get(index).and_then(|tab| tab.db).and_then(|conn| self.db_local_button(conn, g, connected, cx));
        let p = self.db_mut(key)?;
        let core = &p.core;
        let theme = cx.global::<Look>().theme.clone();
        let ok = colors::hsla(theme.ansi[2]);
        let (state, color) = match &core.status {
            Status::Connecting => (t.db_connecting.to_owned(), g.muted),
            Status::Ready(v) => (format!("● {}  ·  {v}", t.db_connected), ok),
            Status::Closed(_) => (format!("● {}", t.db_closed), colors::danger()),
        };
        let closed = match &core.status {
            Status::Closed(reason) => Some(if crate::db::refused(reason) && core.via.is_none() { format!("{reason}\n\n{}", t.db_refused_hint) } else { reason.clone() }),
            _ => None,
        };
        let ready = core.ready();
        let users_on = core.page == Page::Users;
        let mssql = core.dialect.mssql();
        let bar = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(16.))
            .h(px(44.))
            .flex_none()
            .border_b_1()
            .border_color(g.edge)
            .child(icon("database", 16., g.accent))
            .child(div().font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().child(core.name.clone()))
            .child(div().text_size(px(12.)).text_color(g.muted).font_family(crate::ui::pane::MONO).whitespace_nowrap().child(format!("{}@{}", core.target.user, core.target.host)))
            .when_some(core.via.clone(), |d, via| d.child(div().text_size(px(12.)).text_color(g.muted).whitespace_nowrap().child(format!("🔒 {}", t.db_through.replace("{h}", &via)))))
            .child(div().text_size(px(12.)).text_color(color).whitespace_nowrap().child(state))
            .when_some(closed, |d, reason| {
                d.child(div().id("db-why").text_color(colors::danger()).child("ⓘ").tooltip(super::tree::tooltip(reason))).child(chip(g, "db-reconnect", &format!("↻  {}", t.reconnect)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    let waker = cx.global::<crate::ui::Shared>().waker.clone();
                    this.db_do(key, cx, |p, _| p.core.reconnect(&waker));
                })))
            })
            .children(local)
            .child(div().flex_1())
            // Accounts: MariaDB / MySQL only.
            .when(!mssql && ready, |d| {
                d.child(toggle_chip(g, "db-users", &format!("👤  {}", t.db_users), users_on).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.db_do(key, cx, |p, _| p.core.page = if p.core.page == Page::Users { Page::Database } else { Page::Users });
                })))
            })
            .child(icon_button(g, "db-refresh", "refresh", t.files_refresh).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.refresh()))))
            .child(chip(g, "db-terminal", &format!("⌨  {}", t.files_terminal)).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.toggle_db(index, false, window, cx))));
        Some(bar.into_any_element())
    }

    /// The databases and, unfolded, their tables (and their procedures and triggers).
    fn db_tree(&mut self, key: u64, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.db_mut(key)?;
        let filter_field = p.fields.get("filter")?.e.clone();
        let core = &p.core;
        let filter = core.filter.to_lowercase();
        let dbs = core.sorted_databases();
        let mssql = core.dialect.mssql();
        let ready = core.ready();
        let mut rows: Vec<AnyElement> = Vec::new();
        for d in &dbs {
            let tables = core.tables.get(&d.name);
            let name_match = filter.is_empty() || d.name.to_lowercase().contains(&filter);
            let table_match = tables.is_some_and(|ts| ts.iter().any(|x| x.name.to_lowercase().contains(&filter)));
            if !name_match && !table_match {
                continue;
            }
            let open = core.expanded.contains(&d.name) || (!filter.is_empty() && table_match);
            let selected = core.db.as_deref() == Some(d.name.as_str()) && core.table.is_none() && !matches!(core.page, Page::Routines | Page::Triggers | Page::Users);
            let dim = core.is_system_db(&d.name);
            let name = d.name.clone();
            let tip = format!("{}  ·  {}  ·  {}", d.name, dbview::format_size(d.size, t), d.collation);
            let (n1, n2, n3) = (name.clone(), name.clone(), name.clone());
            rows.push(
                tree_row(g, SharedString::from(format!("db-{name}")), selected, 28.)
                    .tooltip(super::tree::tooltip(tip))
                    .child(
                        div()
                            .id(SharedString::from(format!("db-chev-{name}")))
                            .w(px(18.))
                            .flex_none()
                            .flex()
                            .justify_center()
                            .cursor_pointer()
                            .child(icon(if open { "chevron-down" } else { "chevron-right" }, 12., g.muted))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.db_do(key, cx, |p, _| p.core.toggle_db(&n1));
                            })),
                    )
                    .child(icon("database", 13., if dim { g.muted } else { g.accent }))
                    .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_size(px(13.)).text_color(if dim { with_alpha_hsla(g.muted, 0.8) } else { g.text }).child(d.name.clone()))
                    .child(div().px(px(6.)).rounded_full().bg(g.hover).text_size(px(10.5)).text_color(g.muted).child(d.tables.to_string()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.select_db(&n2))))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.db_db_menu(key, n3.clone(), ev.position, cx)))
                    .into_any_element(),
            );
            if !open {
                continue;
            }
            let Some(ts) = tables else {
                rows.push(div().pl(px(40.)).py(px(4.)).text_size(px(12.)).text_color(g.muted).child("…").into_any_element());
                continue;
            };
            for tb in ts.iter().filter(|x| filter.is_empty() || name_match || x.name.to_lowercase().contains(&filter)) {
                let selected = core.db.as_deref() == Some(d.name.as_str()) && core.table.as_deref() == Some(tb.name.as_str());
                let (db1, db2, tb1, tb2, view) = (d.name.clone(), d.name.clone(), tb.name.clone(), tb.name.clone(), tb.view);
                rows.push(
                    tree_row(g, SharedString::from(format!("tb-{}-{}", d.name, tb.name)), selected, 25.)
                        .pl(px(30.))
                        .child(icon(if tb.view { "eye" } else { "list" }, 12., g.muted))
                        .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_size(px(12.5)).text_color(if selected { g.text } else { with_alpha_hsla(g.text, 0.85) }).child(tb.name.clone()))
                        .child(div().text_size(px(10.5)).text_color(with_alpha_hsla(g.muted, 0.8)).child(dbview::short_count(tb.rows)))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.select_table(&db1, &tb1))))
                        .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.db_table_menu(key, db2.clone(), tb2.clone(), view, ev.position, cx)))
                        .into_any_element(),
                );
            }
            // Procedures and functions, triggers: a line each when there are some.
            if filter.is_empty() {
                let counts = [
                    (Page::Routines, ObjectKind::Procedure, t.db_page_routines, core.routines.get(&d.name).map_or(0, Vec::len)),
                    (Page::Triggers, ObjectKind::Trigger, t.db_page_triggers, core.triggers.get(&d.name).map_or(0, Vec::len)),
                ];
                for (page, kind, label, n) in counts.into_iter().filter(|c| c.3 > 0) {
                    let selected = core.db.as_deref() == Some(d.name.as_str()) && core.table.is_none() && core.page == page;
                    let db1 = d.name.clone();
                    rows.push(
                        tree_row(g, SharedString::from(format!("obj-{}-{label}", d.name)), selected, 25.)
                            .pl(px(30.))
                            .child(badge(g, kind, 14., cx))
                            .child(div().flex_1().text_size(px(12.5)).text_color(if selected { g.text } else { with_alpha_hsla(g.text, 0.85) }).child(label))
                            .child(div().text_size(px(10.5)).text_color(with_alpha_hsla(g.muted, 0.8)).child(n.to_string()))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.open_page(&db1, None, page))))
                            .into_any_element(),
                    );
                }
            }
        }
        if core.connecting() {
            rows.push(div().p(px(8.)).text_size(px(12.5)).text_color(g.muted).child(format!("⏳  {}", t.files_connecting_server)).into_any_element());
        }
        if core.databases.is_empty() && ready {
            rows.push(div().p(px(8.)).text_size(px(12.5)).text_color(g.muted).child(t.db_no_databases).into_any_element());
        }
        let scroll = p.tree_scroll.clone();
        let tree = div()
            .w(px(260.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(10.))
            .border_r_1()
            .border_color(g.edge)
            .bg(g.hover)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(field_box(g, filter_field).flex_1())
                    .child(icon_button(g, "db-new-db", "plus", t.db_new_database).when(!ready, |d| d.opacity(0.4)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.db_do(key, cx, |p, _| {
                            if p.core.ready() {
                                p.core.new_database_dialog();
                            }
                        })
                    }))),
            )
            .child(div().id("db-tree").flex_1().min_h_0().overflow_y_scroll().track_scroll(&scroll).flex().flex_col().gap(px(1.)).children(rows));
        let _ = mssql;
        Some(tree.into_any_element())
    }

    fn db_db_menu(&mut self, key: u64, d: String, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let mssql = self.db_mut(key).is_some_and(|p| p.core.dialect.mssql());
        let item = |label: String, act: DbAct| Entry::item_owned(label, PaneAction::Db(act));
        let mut entries = vec![
            item(t.db_open_database.to_owned(), DbAct::OpenDb(key, d.clone())),
            item(format!("+  {}", t.db_new_table), DbAct::NewTable(key, d.clone())),
            item(format!("+  {}", t.db_new_procedure), DbAct::NewObject(key, d.clone(), None, ObjectKind::Procedure)),
            item(format!("+  {}", t.db_new_function), DbAct::NewObject(key, d.clone(), None, ObjectKind::Function)),
            item(format!("+  {}", t.db_new_trigger), DbAct::NewObject(key, d.clone(), None, ObjectKind::Trigger)),
            Entry::Separator,
        ];
        // SQL Server: scripts run, no dump written.
        if !mssql {
            entries.push(item(format!("⤓  {}", t.db_export), DbAct::Export(key, d.clone(), None)));
        }
        entries.push(item(format!("⤒  {}", if mssql { t.db_run_script } else { t.db_import }), DbAct::Import(key, d.clone())));
        entries.push(Entry::Separator);
        entries.push(item(t.db_drop_database.to_owned(), DbAct::DropDb(key, d)));
        self.menu = Some(Menu::new(at, entries));
        cx.notify();
    }

    fn db_table_menu(&mut self, key: u64, d: String, tb: String, view: bool, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let mssql = self.db_mut(key).is_some_and(|p| p.core.dialect.mssql());
        let item = |label: String, act: DbAct| Entry::item_owned(label, PaneAction::Db(act));
        let mut entries = vec![item(t.db_page_content.to_owned(), DbAct::Content(key, d.clone(), tb.clone()))];
        if !view {
            entries.push(item(t.db_rename_table.to_owned(), DbAct::RenameTable(key, d.clone(), tb.clone())));
        }
        entries.push(Entry::Separator);
        if !mssql {
            entries.push(item(format!("⤓  {}", t.db_export_table), DbAct::Export(key, d.clone(), Some(tb.clone()))));
        }
        entries.push(item(format!("⤓  {}", t.db_export_csv), DbAct::ExportCsv(key, d.clone(), tb.clone())));
        if !view && !mssql {
            entries.push(item(format!("🔗  {}", t.db_orphans), DbAct::Orphans(key, d.clone(), tb.clone())));
        }
        if !view {
            entries.push(Entry::Separator);
            entries.push(item(t.db_page_triggers.to_owned(), DbAct::Triggers(key, d.clone(), tb.clone())));
            entries.push(item(format!("+  {}", t.db_new_trigger), DbAct::NewObject(key, d.clone(), Some(tb.clone()), ObjectKind::Trigger)));
        }
        entries.push(Entry::Separator);
        if !view {
            entries.push(item(t.db_truncate.to_owned(), DbAct::Truncate(key, d.clone(), tb.clone())));
        }
        entries.push(item(t.db_drop_table.to_owned(), DbAct::DropTable(key, d, tb, view)));
        self.menu = Some(Menu::new(at, entries));
        cx.notify();
    }

    /// The right side: where we are, the page's tabs, the notices, the page.
    fn db_page_view(&mut self, key: u64, g: &Glass, t: &'static Strings, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.db_mut(key)?;
        // The server hasn't answered yet: nothing to use.
        if p.core.connecting() {
            let core = &p.core;
            let target = format!("{}@{}", core.target.user, core.target.host);
            let via = core.via.as_ref().map(|h| t.db_through.replace("{h}", h)).unwrap_or_default();
            return Some(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(format!("⏳  {}", t.db_connecting_to.replace("{name}", &core.name))))
                    .child(div().text_size(px(12.5)).text_color(g.muted).font_family(crate::ui::pane::MONO).child(target))
                    .child(div().text_size(px(12.)).text_color(g.muted).child(via))
                    .into_any_element(),
            );
        }
        let pages = p.core.pages(t);
        let crumb = p.core.crumb(t);
        let page = p.core.page;
        let theme = cx.global::<Look>().theme.clone();
        let (ok, warn) = (colors::hsla(theme.ansi[2]), colors::hsla(theme.ansi[3]));
        let mut head = div().flex().flex_col().gap(px(8.)).flex_none().child(div().text_size(px(18.)).font_weight(FontWeight::BOLD).child(crumb));
        if page != Page::Users {
            let mut tabs = div().flex().items_center().gap(px(2.));
            for (pg, label) in pages {
                let on = pg == page;
                tabs = tabs.child(
                    div()
                        .id(SharedString::from(format!("db-page-{label}")))
                        .px(px(10.))
                        .h(px(28.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_size(px(13.5))
                        .text_color(if on { g.text } else { g.muted })
                        .when(on, |d| d.border_b_2().border_color(g.accent))
                        .hover(|s| s.bg(g.hover))
                        .child(label)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.page = pg))),
                );
            }
            head = head.child(tabs);
        }
        head = head.child(div().h(px(1.)).bg(g.edge).mb(px(6.)));
        let p = self.db_mut(key)?;
        if let Some(e) = p.core.error_text(t) {
            head = head.child(notice_line(g, "db-error", format!("⚠  {e}"), colors::danger(), cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.error = None))));
        }
        if let Some(n) = &p.core.notice {
            let color = if n.warning { warn } else { ok };
            head = head.child(notice_line(g, "db-notice", n.text.clone(), color, cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.notice = None))));
            if !n.warning {
                // Gone after 5 s: drawn again then.
                let left = Duration::from_secs(5).saturating_sub(n.at.elapsed());
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(left + Duration::from_millis(50)).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
        }
        // Export / import: progress, then how it ended.
        if let Some((what, fraction, on)) = p.core.transfer.clone() {
            let left = p.core.transfer_eta.said(fraction, t);
            let text = if left.is_empty() { format!("{what}  ·  {on}") } else { format!("{what}  ·  {on}  ·  {left}") };
            head = head.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(12.5))
                            .child(format!("⏳  {text}"))
                            .child(chip(g, "db-transfer-stop", &format!("■  {}", t.db_stop)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.cancel_transfer())))),
                    )
                    .child(div().h(px(6.)).w_full().rounded_full().bg(g.hover).child(div().h_full().rounded_full().bg(g.accent).w(gpui::relative(fraction.clamp(0., 1.))))),
            );
        } else if let Some((text, kind, retry)) = p.core.transfer_end(t) {
            let color = match kind {
                0 => ok,
                1 => warn,
                _ => colors::danger(),
            };
            head = head.child(notice_line(g, "db-transfer-done", text, color, cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.transfer_done = None))));
            if retry {
                head = head.child(div().flex().child(chip(g, "db-retry-fk", &format!("↻  {}", t.db_retry_without_fk)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, t| p.core.retry_import_without_fk(t))))));
            }
        }
        let body = match page {
            Page::Database => self.db_database_page(key, g, t, cx),
            Page::Content => self.db_content_page(key, g, t, window, cx),
            Page::Structure => self.db_structure_page(key, g, t, cx),
            Page::Sql => self.db_sql_page(key, g, t, cx),
            Page::Users => self.db_users_page(key, g, t, cx),
            Page::Routines => self.db_objects_page(key, Group::Routines, g, t, window, cx),
            Page::Triggers => self.db_objects_page(key, Group::Triggers, g, t, window, cx),
        };
        Some(div().size_full().flex().flex_col().child(head).child(div().flex_1().min_h_0().flex().flex_col().children(body)).into_any_element())
    }

    /// A database's tables: searched, ticked to drop or empty them, opened.
    fn db_database_page(&mut self, key: u64, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.db_mut(key)?;
        let d = p.core.db.clone()?;
        let search = p.fields.get("tables")?.e.clone();
        let Some((tables, full)) = p.core.searched_tables(&d) else { return Some(loading(g)) };
        let size: u64 = full.iter().map(|x| x.size).sum();
        let wanted = !p.core.table_search.1.trim().is_empty();
        let count = if wanted { t.db_tables_found.replace("{n}", &tables.len().to_string()).replace("{all}", &full.len().to_string()) } else { t.db_tables_count.replace("{n}", &full.len().to_string()) };
        let busy = p.core.transfer.is_some();
        let mssql = p.core.dialect.mssql();
        let ticked = p.core.ticked.1.clone();
        let (d1, d2, d3) = (d.clone(), d.clone(), d.clone());
        let toolbar = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .flex_none()
            .child(field_box(g, search).w(px(220.)).flex_none())
            .child(div().text_size(px(12.5)).text_color(g.muted).child(format!("{count}  ·  {}", dbview::format_size(size, t))))
            .child(div().flex_1())
            .child(accent_button(g, "db-new-table", &format!("+  {}", t.db_new_table)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.new_table_dialog(&d1)))))
            .when(!mssql, |d| d.child(chip(g, "db-export", &format!("⤓  {}", t.db_export)).when(busy, |d| d.opacity(0.4)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| if p.core.transfer.is_none() { p.core.export_dialog(d2.clone(), None) })))))
            .child(chip(g, "db-import", &format!("⤒  {}", if mssql { t.db_run_script } else { t.db_import })).when(busy, |d| d.opacity(0.4)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| if p.core.transfer.is_none() { p.core.import_dialog(d3.clone()) }))));
        let mut page = div().size_full().flex().flex_col().gap(px(8.)).child(toolbar);
        // Tables ticked: dropped or emptied all at once.
        if !ticked.is_empty() {
            let emptied = full.iter().filter(|x| ticked.contains(&x.name) && !x.view).count();
            page = page.child(
                selection_bar(g)
                    .child(div().text_size(px(12.5)).child(t.db_tables_selected.replace("{n}", &ticked.len().to_string())))
                    .child(div().flex_1())
                    .child(chip(g, "db-ticked-cancel", t.cancel).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.ticked.1.clear()))))
                    .when(emptied > 0, |d| d.child(chip(g, "db-ticked-empty", &t.db_truncate_tables.replace("{n}", &emptied.to_string())).text_color(colors::danger()).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, t| p.core.drop_ticked(false, t))))))
                    .child(danger_button(g, "db-ticked-drop", &format!("🗑  {}", t.db_drop_tables.replace("{n}", &ticked.len().to_string()))).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, t| p.core.drop_ticked(true, t))))),
            );
        }
        let columns: Vec<String> = [t.db_col_table, t.db_col_type, t.db_col_engine, t.db_col_rows, t.db_col_size, t.db_col_collation, t.db_col_comment].iter().map(|s| s.to_string()).collect();
        let rows: Vec<Vec<Cell>> = tables
            .iter()
            .map(|x| vec![Cell::Text(x.name.clone()), Cell::Text(if x.view { "VIEW".into() } else { "TABLE".into() }), Cell::Text(x.engine.clone()), Cell::Text(format!("~{}", x.rows)), Cell::Text(dbview::format_size(x.size, t)), Cell::Text(x.collation.clone()), Cell::Text(x.comment.clone())])
            .collect();
        let selection: Vec<bool> = tables.iter().map(|x| ticked.contains(&x.name)).collect();
        let names: Vec<String> = tables.iter().map(|x| x.name.clone()).collect();
        let grid = self.db_grid(key, super::dbgrid::GridKind::Tables(names), SharedString::from(format!("db-tables-{d}")), columns, rows, Some(selection), None, g, cx);
        Some(page.child(div().flex_1().min_h_0().flex().child(grid)).into_any_element())
    }

    /// A table's structure: its columns (double-clicked to change one), indexes, CREATE TABLE.
    fn db_structure_page(&mut self, key: u64, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.db_mut(key)?;
        let (d, tb) = (p.core.db.clone()?, p.core.table.clone()?);
        let Some((_, _, s)) = p.core.structure.as_ref().filter(|(a, b, _)| *a == d && *b == tb) else { return Some(loading(g)) };
        let s = s.clone();
        let scroll = p.page_scroll.clone();
        let cols: Vec<String> = [t.db_col_name, t.db_col_type, t.db_col_null, t.db_col_key, t.db_col_default, t.db_col_extra, t.db_col_comment].iter().map(|s| s.to_string()).collect();
        let shown: Vec<Vec<Cell>> = s.columns.iter().map(|c| c.iter().take(7).cloned().collect()).collect();
        let h = (s.columns.len() as f32 + 1.) * 26. + 8.;
        let columns = self.db_grid(key, super::dbgrid::GridKind::Columns, SharedString::from(format!("db-cols-{d}-{tb}")), cols, shown, None, None, g, cx);
        let icols: Vec<String> = [t.db_col_name, t.db_columns, t.db_col_unique, t.db_col_type].iter().map(|s| s.to_string()).collect();
        let ih = (s.indexes.len() as f32 + 1.) * 26. + 8.;
        let indexes = self.db_grid(key, super::dbgrid::GridKind::Plain, SharedString::from(format!("db-idx-{d}-{tb}")), icols, s.indexes.clone(), None, None, g, cx);
        let create = s.create.clone();
        let label = |text: String| div().text_size(px(11.5)).font_weight(FontWeight::BOLD).text_color(g.muted).child(text);
        Some(
            div()
                .id("db-structure")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(label(t.db_columns.to_uppercase()))
                        .child(div().text_size(px(11.5)).text_color(with_alpha_hsla(g.muted, 0.8)).child(t.db_column_hint))
                        .child(div().flex_1())
                        .child(accent_button(g, "db-add-column", &format!("+  {}", t.db_add_column)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.new_column_dialog())))),
                )
                .child(div().h(px(h)).flex_none().flex().child(columns))
                .child(div().h(px(10.)))
                .child(label(t.db_indexes.to_uppercase()))
                .child(div().h(px(ih)).flex_none().flex().child(indexes))
                .child(div().h(px(10.)))
                .child(div().flex().items_center().gap(px(8.)).child(label("CREATE TABLE".into())).child(chip(g, "db-copy-create", t.db_copy).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(create.clone()));
                    this.db_do(key, cx, |_, _| {});
                }))))
                .child(code_box(g, &s.create, None, cx))
                .into_any_element(),
        )
    }

    /// The server's accounts; the one picked, with what it may do.
    fn db_users_page(&mut self, key: u64, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.db_mut(key)?;
        p.core.users_shown();
        let n = p.core.users.as_ref().map_or(0, Vec::len);
        let toolbar = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .flex_none()
            .child(div().text_size(px(12.5)).text_color(g.muted).child(t.db_users_count.replace("{n}", &n.to_string())))
            .child(div().flex_1())
            .child(icon_button(g, "db-users-reload", "refresh", t.files_refresh).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.reload_users()))))
            .child(accent_button(g, "db-new-user", &format!("+  {}", t.db_new_user)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, _| p.core.new_user_dialog()))));
        let Some(users) = p.core.users.clone() else { return Some(div().size_full().flex().flex_col().gap(px(8.)).child(toolbar).child(loading(g)).into_any_element()) };
        let user = p.core.user.clone();
        let grants = p.core.grants.clone();
        let columns = vec![t.db_user.to_owned(), t.db_host.to_owned()];
        let rows: Vec<Vec<Cell>> = users.iter().map(|u| vec![Cell::Text(u.user.clone()), Cell::Text(u.host.clone())]).collect();
        let accounts: Vec<(String, String)> = users.iter().map(|u| (u.user.clone(), u.host.clone())).collect();
        let grid = self.db_grid(key, super::dbgrid::GridKind::Users(accounts), SharedString::from("db-users"), columns, rows, None, None, g, cx);
        let mut page = div().size_full().flex().flex_col().gap(px(8.)).child(toolbar).child(div().when(user.is_some(), |d| d.h(gpui::relative(0.45)).flex_none()).when(user.is_none(), |d| d.flex_1()).min_h_0().flex().child(grid));
        let Some((u, h)) = user else { return Some(page.into_any_element()) };
        let act = |id: &'static str, label: String, n: u8, danger: bool| {
            chip(g, id, &label).when(danger, |d| d.text_color(colors::danger())).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.db_do(key, cx, |p, t| p.core.user_action(n, t))))
        };
        page = page.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .pt(px(8.))
                .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).font_family(crate::ui::pane::MONO).child(format!("{u}@{h}")))
                .child(div().flex_1())
                .child(act("db-user-password", format!("🔑  {}", t.db_change_password), 3, false))
                .child(act("db-user-grant", format!("+  {}", t.db_add_grant), 2, false))
                .child(act("db-user-revoke", t.db_revoke_all.to_owned(), 1, false))
                .child(act("db-user-drop", format!("🗑  {}", t.db_drop_user), 0, true)),
        );
        match grants.filter(|(gu, gh, _)| *gu == u && *gh == h) {
            Some((_, _, grants)) => {
                // The password's hash stays out of sight.
                let lines: Vec<String> = grants
                    .iter()
                    .map(|gr| match gr.find(" IDENTIFIED BY PASSWORD ") {
                        Some(i) => format!("{} IDENTIFIED BY PASSWORD '…'", &gr[..i]),
                        None => gr.clone(),
                    })
                    .collect();
                page = page.child(div().id("db-grants").flex_1().min_h_0().overflow_y_scroll().p(px(12.)).rounded(px(8.)).bg(g.hover).flex().flex_col().gap(px(4.)).children(lines.into_iter().map(|l| div().font_family(crate::ui::pane::MONO).text_size(px(12.5)).child(l))));
            }
            None => page = page.child(loading(g)),
        }
        Some(page.into_any_element())
    }
}

// Pieces of the view.

pub(super) fn loading(g: &Glass) -> AnyElement {
    div().p(px(10.)).text_size(px(12.5)).text_color(g.muted).child("⏳").into_any_element()
}

pub(super) fn tree_row(g: &Glass, id: SharedString, selected: bool, h: f32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(h))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.))
        .pr(px(6.))
        .rounded(px(6.))
        .cursor_pointer()
        .when(selected, |d| d.bg(g.picked).border_l_2().border_color(g.accent))
        .when(!selected, |d| d.hover(|s| s.bg(g.hover)))
}

/// A letter in a colored square: P, F or T.
pub(super) fn badge(g: &Glass, kind: ObjectKind, size: f32, cx: &gpui::App) -> gpui::Div {
    let theme = &cx.global::<Look>().theme;
    let (letter, color) = match kind {
        ObjectKind::Procedure => ("P", g.accent),
        ObjectKind::Function => ("F", colors::hsla(theme.ansi[5])),
        ObjectKind::Trigger => ("T", colors::hsla(theme.ansi[3])),
    };
    div().size(px(size)).flex_none().rounded(px(size * 0.28)).bg(with_alpha_hsla(color, 0.18)).text_color(color).font_family(crate::ui::pane::MONO).text_size(px(size * 0.6)).flex().items_center().justify_center().child(letter)
}

pub(super) fn field_box(g: &Glass, field: Entity<Field>) -> gpui::Div {
    div().h(px(28.)).px(px(8.)).rounded(px(8.)).border_1().border_color(g.edge).bg(g.hover).flex().items_center().overflow_hidden().text_size(px(12.5)).child(field)
}

pub(super) fn chip(g: &Glass, id: impl Into<gpui::ElementId>, label: &str) -> gpui::Stateful<gpui::Div> {
    div().id(id).px(px(12.)).py(px(5.)).rounded_full().flex_none().cursor_pointer().text_size(px(12.5)).bg(g.hover).border_1().border_color(g.edge).hover(|s| s.bg(g.picked)).whitespace_nowrap().child(label.to_owned())
}

/// A small button that opens a list.
pub(super) fn drop_chip(g: &Glass, id: impl Into<gpui::ElementId>) -> gpui::Stateful<gpui::Div> {
    div().id(id).size(px(28.)).flex_none().rounded(px(8.)).border_1().border_color(g.edge).bg(g.hover).flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(g.picked)).child(icon("chevron-down", 12., g.muted))
}

pub(super) fn toggle_chip(g: &Glass, id: impl Into<gpui::ElementId>, label: &str, on: bool) -> gpui::Stateful<gpui::Div> {
    chip(g, id, label).when(on, |d| d.bg(g.picked).border_color(g.accent))
}

pub(super) fn accent_button(g: &Glass, id: impl Into<gpui::ElementId>, label: &str) -> gpui::Stateful<gpui::Div> {
    div().id(id).px(px(12.)).py(px(5.)).rounded(px(8.)).flex_none().cursor_pointer().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).bg(g.accent).text_color(g.on_accent).whitespace_nowrap().child(label.to_owned())
}

pub(super) fn danger_button(_g: &Glass, id: impl Into<gpui::ElementId>, label: &str) -> gpui::Stateful<gpui::Div> {
    div().id(id).px(px(12.)).py(px(5.)).rounded(px(8.)).flex_none().cursor_pointer().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).bg(colors::danger()).text_color(gpui::white()).whitespace_nowrap().child(label.to_owned())
}

pub(super) fn icon_button(g: &Glass, id: impl Into<gpui::ElementId>, glyph: &'static str, tip: &'static str) -> gpui::Stateful<gpui::Div> {
    div().id(id).size(px(26.)).flex_none().rounded(px(8.)).flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(g.hover)).tooltip(super::tree::tooltip(tip)).child(icon(glyph, 14., g.muted))
}

pub(super) fn checkbox(g: &Glass, on: bool, some: bool) -> gpui::Div {
    div()
        .size(px(14.))
        .flex_none()
        .rounded(px(4.))
        .border_1()
        .border_color(if on || some { g.accent } else { with_alpha_hsla(g.muted, 0.8) })
        .when(on || some, |d| d.bg(g.accent).text_color(g.on_accent).flex().items_center().justify_center().text_size(px(10.)).child(if on { "✓" } else { "–" }))
}

pub(super) fn selection_bar(g: &Glass) -> gpui::Div {
    div().flex().items_center().gap(px(8.)).px(px(10.)).py(px(4.)).rounded(px(8.)).flex_none().bg(with_alpha_hsla(g.accent, 0.1)).border_1().border_color(with_alpha_hsla(g.accent, 0.4))
}

pub(super) fn notice_line(_g: &Glass, id: &'static str, text: String, color: gpui::Hsla, close: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .text_size(px(12.5))
        .text_color(color)
        .child(div().flex_1().min_w_0().children(text.lines().map(|l| div().child(l.to_owned())).collect::<Vec<_>>()))
        .child(div().id(id).px(px(6.)).rounded(px(4.)).cursor_pointer().child("✕").on_click(close))
        .into_any_element()
}

/// SQL (or any code) shown in a box, colored, selectable lines not needed: copied with its button.
pub(super) fn code_box(g: &Glass, text: &str, max_h: Option<f32>, cx: &gpui::App) -> AnyElement {
    let spans = crate::codetext::spans(text, crate::codetext::Syntax::detect("query.sql"));
    let theme = cx.global::<Look>().theme.clone();
    let colors_of = |k: crate::codetext::Kind| {
        use crate::codetext::Kind;
        colors::hsla(match k {
            Kind::Text => theme.text,
            Kind::Comment => theme.text_muted,
            Kind::Str => theme.ansi[2],
            Kind::Number => theme.ansi[3],
            Kind::Keyword => theme.ansi[5],
            Kind::Key => theme.ansi[4],
            Kind::Tag => theme.ansi[6],
        })
    };
    let mut lines: Vec<AnyElement> = Vec::new();
    for (line_start, line) in line_starts(text) {
        let runs: Vec<(std::ops::Range<usize>, gpui::HighlightStyle)> = spans
            .iter()
            .filter(|(r, _)| r.end > line_start && r.start < line_start + line.len())
            .map(|(r, k)| {
                let a = r.start.max(line_start) - line_start;
                let b = r.end.min(line_start + line.len()) - line_start;
                (a..b, gpui::HighlightStyle { color: Some(colors_of(*k)), ..Default::default() })
            })
            .filter(|(r, _)| r.start < r.end && line.is_char_boundary(r.start) && line.is_char_boundary(r.end))
            .collect();
        let text = SharedString::from(if line.is_empty() { " ".to_owned() } else { line.to_owned() });
        lines.push(div().child(gpui::StyledText::new(text).with_highlights(runs)).into_any_element());
    }
    div()
        .id(SharedString::from(format!("code-box-{}", text.len())))
        .w_full()
        .when_some(max_h, |d, h| d.max_h(px(h)))
        .overflow_y_scroll()
        .p(px(10.))
        .rounded(px(8.))
        .bg(g.hover)
        .font_family(crate::ui::pane::MONO)
        .text_size(px(12.5))
        .flex()
        .flex_col()
        .children(lines)
        .into_any_element()
}

fn line_starts(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut at = 0;
    for line in text.split('\n') {
        out.push((at, line.trim_end_matches('\r')));
        at += line.len() + 1;
    }
    out
}

/// A SQL editor bound to a string of the view: plain (no line numbers), with a hint.
pub(super) fn sql_editor(text: &str, hint: String, cx: &mut Context<Shell>) -> Entity<CodeEditor> {
    let syntax = crate::codetext::Syntax::detect("query.sql");
    cx.new(|cx| {
        let mut e = CodeEditor::new(text.to_owned(), syntax, "  ".into(), cx);
        e.plain = true;
        e.placeholder = Some(hint.into());
        e
    })
}

impl Shell {
    /// The SQL editors of the view made (once), kept in step with their strings; their changes
    /// followed by the suggestions.
    fn db_editors(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(p) = self.db_mut(key) else { return };
        let hint = p.core.table.as_deref().map(|tb| format!("SELECT * FROM {} WHERE …", p.core.dialect.local_table(tb))).unwrap_or_default();
        let want_table = p.table_sql.is_none();
        let tabs: Vec<(u32, String)> = p.core.sql_tabs.iter().filter(|tab| !p.sql.contains_key(&tab.id)).map(|tab| (tab.id, tab.sql.clone())).collect();
        let code_id = p.core.code.as_ref().map(|c| format!("{}/{:?}/{:?}/{}/{}", c.db, c.kind, c.name, c.sql_mode, c.revision));
        let code_text = p.core.code.as_ref().map(|c| if c.sql_mode || c.form.is_none() { c.text.clone() } else { c.form.as_ref().map(|f| f.body.clone()).unwrap_or_default() });
        let code_stale = code_id.as_ref() != p.code.as_ref().map(|(id, _)| id);
        if want_table {
            let e = sql_editor("", hint.clone(), cx);
            let sub = cx.subscribe_in(&e, window, move |this, _, ev: &CodeEvent, window, cx| this.db_sql_event(key, SqlField::Table, ev, window, cx));
            if let Some(p) = self.db_mut(key) {
                p.table_sql = Some(Bound { e, last: String::new() });
                p._subs.push(sub);
            }
        }
        for (id, text) in tabs {
            let e = sql_editor(&text, t.db_sql_hint.to_owned(), cx);
            let sub = cx.subscribe_in(&e, window, move |this, _, ev: &CodeEvent, window, cx| this.db_sql_event(key, SqlField::Tab(id), ev, window, cx));
            if let Some(p) = self.db_mut(key) {
                p.sql.insert(id, Bound { e, last: text });
                p._subs.push(sub);
            }
        }
        if code_stale {
            let made = match (code_id, code_text) {
                (Some(id), Some(text)) => {
                    let e = sql_editor(&text, String::new(), cx);
                    let sub = cx.subscribe_in(&e, window, move |this, _, ev: &CodeEvent, window, cx| this.db_sql_event(key, SqlField::Code, ev, window, cx));
                    if let Some(p) = self.db_mut(key) {
                        p._subs.push(sub);
                    }
                    Some((id, Bound { e, last: text }))
                }
                _ => None,
            };
            if let Some(p) = self.db_mut(key) {
                p.code = made;
            }
        }
        let Some(p) = self.db_mut(key) else { return };
        let core = &mut p.core;
        if let Some(b) = &mut p.table_sql {
            b.e.update(cx, |e, _| e.placeholder = Some(hint.into()));
            b.sync(&mut core.table_sql, cx);
        }
        // Closed tabs: their editors go.
        p.sql.retain(|id, _| core.sql_tabs.iter().any(|tab| tab.id == *id));
        for tab in &mut core.sql_tabs {
            if let Some(b) = p.sql.get_mut(&tab.id) {
                b.sync(&mut tab.sql, cx);
            }
        }
        if let (Some((_, b)), Some(c)) = (&mut p.code, &mut core.code) {
            if c.sql_mode || c.form.is_none() {
                b.sync(&mut c.text, cx);
            } else if let Some(f) = &mut c.form {
                b.sync(&mut f.body, cx);
            }
        }
    }
}

/// Development: the next step of RONNIE_GPUI_DB_OPEN, once connected and a second after the last
/// (`db:shop`, `table:shop/orders`, `page:structure`, `dialog:insert`, `open:P:name`, `sql:SELECT 1`).
fn dev_steps(page: &mut DbPage) {
    if page.dev.0.is_empty() || !page.core.ready() || page.core.databases.is_empty() || page.dev.1.elapsed() < std::time::Duration::from_millis(1200) {
        return;
    }
    let step = page.dev.0.remove(0);
    page.dev.1 = std::time::Instant::now();
    let core = &mut page.core;
    let t = crate::i18n::Lang::Fr.strings();
    let db = core.db.clone().unwrap_or_default();
    let (what, arg) = step.split_once(':').unwrap_or((step.as_str(), ""));
    match what {
        "db" => core.select_db(arg),
        "table" => {
            if let Some((d, tb)) = arg.split_once('/') {
                core.select_table(d, tb);
            }
        }
        "page" => {
            let p = match arg {
                "structure" => Page::Structure,
                "sql" => Page::Sql,
                "routines" => Page::Routines,
                "triggers" => Page::Triggers,
                "users" => Page::Users,
                "database" => Page::Database,
                _ => Page::Content,
            };
            let table = core.table.clone();
            core.open_page(&db, table.as_deref(), p);
        }
        "dialog" => match arg {
            "newtable" => core.new_table_dialog(&db),
            "insert" => core.insert_row_dialog(),
            "column" => core.new_column_dialog(),
            "editcolumn" => core.edit_column_dialog(1),
            "newuser" => core.new_user_dialog(),
            "newdb" => core.new_database_dialog(),
            "export" => core.export_dialog(db, core.table.clone()),
            _ => {}
        },
        "open" => {
            use crate::dbview::objects::Act;
            let (k, name) = arg.split_once(':').unwrap_or(("P", arg));
            let kind = match k {
                "F" => ObjectKind::Function,
                "T" => ObjectKind::Trigger,
                _ => ObjectKind::Procedure,
            };
            core.object_act(Act::Open(kind, name.to_owned()), t);
        }
        "new" => {
            use crate::dbview::objects::Act;
            core.object_act(Act::New(if arg == "T" { ObjectKind::Trigger } else if arg == "F" { ObjectKind::Function } else { ObjectKind::Procedure }), t);
        }
        "set" => {
            let (field, value) = arg.split_once('=').unwrap_or((arg, ""));
            match &mut core.dialog {
                Some(dbview::Dialog::NewDatabase { name, .. } | dbview::Dialog::RenameTable { name, .. }) => *name = value.to_owned(),
                Some(dbview::Dialog::Insert(fields)) => {
                    if let Some(f) = fields.iter_mut().find(|f| f.name == field) {
                        f.text = value.to_owned();
                        f.mode = dbview::FieldMode::Value;
                    }
                }
                _ => {}
            }
        }
        "ok" => core.dialog_done(true, t),
        "mode" => core.object_act(crate::dbview::objects::Act::Mode(arg == "sql"), t),
        "run" => core.object_act(crate::dbview::objects::Act::Run(arg.to_owned()), t),
        "sql" => {
            let k = core.sql_tab;
            if let Some(tab) = core.sql_tabs.get_mut(k) {
                tab.sql = arg.to_owned();
            }
            core.run_sql(t);
        }
        _ => {}
    }
}
