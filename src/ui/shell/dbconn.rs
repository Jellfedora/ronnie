//! The database connection editor: the server (MariaDB / MySQL or SQL Server), its address, through an
//! SSH host or not, the login, the database opened first, the color, a connection test.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use gpui::{AnyElement, ClickEvent, Context, Entity, Window, div, prelude::*, px};
use uuid::Uuid;

use super::Shell;
use super::editors::{Editor, Kind, boxed, capitalized, chip, line, note, pill};
use crate::config::{DbConnection, Engine};
use crate::i18n::Strings;
use crate::ssh;
use crate::ui::colors::{self, Glass};
use crate::ui::field::Field;

pub(super) struct DbConnEditor {
    /// What isn't typed in a field: the server, the SSH host, the certificate, the color.
    pub(super) draft: DbConnection,
    pub(super) name: Entity<Field>,
    pub(super) host: Entity<Field>,
    pub(super) port: Entity<Field>,
    pub(super) user: Entity<Field>,
    pub(super) password: Entity<Field>,
    pub(super) database: Entity<Field>,
    pub(super) password_changed: bool,
    reveal: bool,
    is_new: bool,
    error: Option<String>,
    /// "Test the connection": waiting (with its SSH forward, kept until it ends), then its outcome.
    testing: Option<(Receiver<Result<String, String>>, Option<u32>)>,
    tested: Option<Result<String, String>>,
    /// A copy of this connection: saved right after it in the island.
    copy_of: Option<Uuid>,
    /// The list of SSH hosts open.
    hosts_open: bool,
}

fn field(placeholder: &str, text: &str, cx: &mut Context<Shell>) -> Entity<Field> {
    let (placeholder, text) = (placeholder.to_owned(), text.to_owned());
    cx.new(|cx| {
        let mut f = Field::new(placeholder, cx);
        if !text.is_empty() {
            f.set_text(text, cx);
        }
        f
    })
}

impl DbConnEditor {
    /// The connection as typed.
    fn typed(&self, cx: &gpui::App) -> (DbConnection, String) {
        let text = |f: &Entity<Field>| f.read(cx).text().trim().to_owned();
        let mut d = self.draft.clone();
        d.name = text(&self.name);
        d.host = text(&self.host);
        d.user = text(&self.user);
        d.database = Some(text(&self.database)).filter(|x| !x.is_empty());
        (d, text(&self.port))
    }
}

impl Shell {
    /// The editor on connection `id`, or a new one (None).
    pub(super) fn edit_db(&mut self, id: Option<Uuid>, window: &mut Window, cx: &mut Context<Self>) {
        match id.and_then(|id| self.config.databases.iter().find(|c| c.id == id)) {
            Some(c) => {
                let c = c.clone();
                self.open_db_editor(c, false, None, None, window, cx);
            }
            None => self.open_db_editor(DbConnection::new(), true, None, None, window, cx),
        }
    }

    /// A new connection to the server found on this computer, as its user.
    pub(super) fn add_local_db(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut c = DbConnection::new();
        c.name = "Local".into();
        c.user = std::env::var("USER").unwrap_or_default();
        self.open_db_editor(c, true, None, None, window, cx);
    }

    /// A copy of connection `id`, as a new one (with the same saved password), to change before saving.
    pub(super) fn duplicate_db(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.config.databases.iter().find(|c| c.id == id) else { return };
        let mut copy = c.clone();
        copy.id = Uuid::new_v4();
        copy.name = self.copy_name(&c.name, |n| self.config.databases.iter().any(|c| c.name == n));
        let password = c.password_saved.then(|| ssh::load_password(id)).flatten();
        copy.password_saved = false;
        self.open_db_editor(copy, true, Some(id), password, window, cx);
    }

    pub(super) fn open_db_editor(&mut self, draft: DbConnection, is_new: bool, copy_of: Option<Uuid>, password: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let mssql = draft.engine == Engine::Sqlserver;
        let saved = draft.password_saved;
        let mut editor = DbConnEditor {
            name: field(&draft.host, &draft.name, cx),
            host: field(if mssql { t.db_mssql_host_hint } else { t.db_host_hint }, &draft.host, cx),
            port: field(&draft.engine.default_port().to_string(), &draft.port.to_string(), cx),
            user: field(if mssql { "sa" } else { "root" }, &draft.user, cx),
            password: cx.new(|cx| Field::new(if saved { t.password_saved } else { t.optional }, cx).secret()),
            database: field(t.optional, draft.database.as_deref().unwrap_or_default(), cx),
            password_changed: false,
            reveal: false,
            is_new,
            error: None,
            testing: None,
            tested: None,
            copy_of,
            hosts_open: false,
            draft,
        };
        if let Some(password) = password {
            editor.password.update(cx, |f, cx| f.set_text(password, cx));
            editor.password_changed = true;
        }
        let first = editor.name.clone();
        self.open_editor(Editor::Db(Box::new(editor)), window, cx);
        window.focus(&first.read(cx).focus.clone());
    }

    /// Through an SSH host, the server's own address (or "localhost", maybe ::1 there) is 127.0.0.1 as
    /// seen from it: MariaDB often listens only there.
    fn via_ssh_host(&self, d: &mut DbConnection) {
        let Some(host) = d.ssh.and_then(|id| self.config.ssh.iter().find(|h| h.id == id)) else { return };
        let address = crate::db::clean_host(&d.host);
        if address.is_empty() || address.eq_ignore_ascii_case("localhost") || address.eq_ignore_ascii_case(host.host.trim()) {
            d.host = "127.0.0.1".into();
        }
    }

    pub(super) fn test_db(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Editor::Db(e)) = &self.editor else { return };
        let (mut d, port) = e.typed(cx);
        self.via_ssh_host(&mut d);
        let Some(Editor::Db(e)) = &mut self.editor else { return };
        if d.host != e.host.read(cx).text().trim() {
            let host = d.host.clone();
            e.host.update(cx, |f, cx| f.set_text(host, cx));
        }
        let port = port.parse::<u16>().ok().filter(|p| *p > 0).unwrap_or(d.engine.default_port());
        let password = if e.password_changed || !d.password_saved { Some(e.password.read(cx).text().to_owned()).filter(|p| !p.is_empty()) } else { ssh::load_password(d.id) };
        let host = d.ssh.and_then(|id| self.config.ssh.iter().find(|h| h.id == id)).cloned();
        let target = crate::db::Target { host: crate::db::clean_host(&d.host), port, user: d.user.clone(), password, database: d.database.clone(), tunnel: host.as_ref().map(|h| h.tunnel_command()), engine: d.engine, trust_cert: d.trust_cert };
        let shared = cx.global::<crate::ui::Shared>();
        let (rx, pid) = crate::db::test(&shared.waker, target);
        // The forward's ssh may ask for the host's password or key: in the window.
        if let (Some(pid), Some(h)) = (pid, &host) {
            shared.askpass.allow_interactive(pid, h);
        }
        let Some(Editor::Db(e)) = &mut self.editor else { return };
        e.tested = None;
        e.error = None;
        e.testing = Some((rx, pid));
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(150)).await;
                let done = this.update(cx, |this, cx| {
                    let Some(Editor::Db(e)) = &mut this.editor else { return true };
                    let Some((rx, _)) = &e.testing else { return true };
                    let outcome = match rx.try_recv() {
                        Ok(outcome) => Some(outcome),
                        Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                        Err(_) => None,
                    };
                    e.tested = outcome;
                    e.testing = None;
                    cx.notify();
                    true
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// Validates and stores the connection, with its saved password; an open view reconnects with it.
    pub(super) fn save_db(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(Editor::Db(e)) = &self.editor else { return };
        let (mut c, port) = e.typed(cx);
        self.via_ssh_host(&mut c);
        let Some(Editor::Db(e)) = &mut self.editor else { return };
        c.host = crate::db::clean_host(&c.host);
        if c.host.is_empty() {
            e.error = Some(t.host_required.to_owned());
            cx.notify();
            return;
        }
        let Some(port) = port.parse::<u16>().ok().filter(|p| *p > 0) else {
            e.error = Some(t.invalid_port.to_owned());
            cx.notify();
            return;
        };
        c.port = port;
        if c.name.is_empty() {
            c.name = c.host.clone();
        }
        if e.password_changed {
            let password = e.password.read(cx).text().to_owned();
            if password.is_empty() {
                ssh::delete_password(c.id);
                c.password_saved = false;
            } else {
                match ssh::save_password(c.id, &password) {
                    Ok(()) => c.password_saved = true,
                    Err(err) => {
                        e.error = Some(format!("{} : {err}", t.keychain_failed));
                        cx.notify();
                        return;
                    }
                }
            }
        }
        let copy_of = e.copy_of;
        match self.config.databases.iter_mut().find(|x| x.id == c.id) {
            Some(existing) => *existing = c.clone(),
            None => self.config.databases.push(c.clone()),
        }
        // A copy goes right after its original, in its group.
        if let Some(original) = copy_of {
            let list = match self.config.groups.iter_mut().find(|g| g.items.contains(&original)) {
                Some(g) => &mut g.items,
                None => &mut self.config.ungrouped,
            };
            if let Some(at) = list.iter().position(|i| *i == original) {
                list.insert(at + 1, c.id);
            }
        }
        self.config.normalize();
        // An open view reconnects with the new settings.
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.db == Some(c.id)) {
            tab.db_page = None;
            tab.name = Some(c.name.clone());
            tab.color = c.color;
        }
        self.close_editor(window, cx);
    }

    /// A connection forgotten: its tab closed, its password too.
    pub(super) fn delete_db(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.tabs.iter().position(|t| t.db == Some(id)) {
            self.close_tab(i, window, cx);
        }
        self.config.databases.retain(|c| c.id != id);
        ssh::delete_password(id);
    }

    pub(super) fn db_conn_body(&self, e: &DbConnEditor, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> (String, Vec<AnyElement>, Vec<AnyElement>) {
        let mut body: Vec<AnyElement> = Vec::new();
        let d = &e.draft;
        let mssql = d.engine == Engine::Sqlserver;
        // The server.
        let engines = [Engine::Mysql, Engine::Sqlserver].into_iter().enumerate().map(|(k, engine)| {
            chip(g, ("engine", k), engine.label(), d.engine == engine)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(Editor::Db(e)) = &mut this.editor
                        && e.draft.engine != engine
                    {
                        let before = e.draft.engine;
                        e.draft.engine = engine;
                        // The other server's usual port follows.
                        let port = e.port.read(cx).text().trim().to_owned();
                        if port.is_empty() || port == before.default_port().to_string() {
                            e.port.update(cx, |f, cx| {
                                f.set_text(engine.default_port().to_string(), cx);
                                f.set_placeholder(engine.default_port().to_string());
                            });
                        }
                        let mssql = engine == Engine::Sqlserver;
                        e.host.update(cx, |f, _| f.set_placeholder(if mssql { t.db_mssql_host_hint } else { t.db_host_hint }.to_owned()));
                        e.user.update(cx, |f, _| f.set_placeholder(if mssql { "sa" } else { "root" }.to_owned()));
                        e.tested = None;
                    }
                    cx.notify();
                }))
                .into_any_element()
        });
        body.push(line(g, t.db_engine, div().flex().flex_wrap().gap(px(6.)).children(engines).into_any_element()));
        body.push(line(g, t.db_name, boxed(g, &e.name, false, false)));
        // Its address.
        let hint = match (d.ssh.is_some(), mssql) {
            (true, _) => t.db_via_ssh_hint,
            (false, true) => t.db_mssql_hint,
            (false, false) => t.db_localhost_hint,
        };
        body.push(line(
            g,
            &format!("{}  ·  {}", t.db_host, t.db_port),
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().flex().gap(px(8.)).child(div().flex_1().min_w_0().child(boxed(g, &e.host, false, false))).child(div().w(px(80.)).flex_none().child(boxed(g, &e.port, false, false))))
                .child(note(g.muted, hint))
                .into_any_element(),
        ));
        // Through an SSH host: for servers that only listen on their own machine.
        let hosts: Vec<(Uuid, String)> = self.config.ssh.iter().map(|h| (h.id, if h.name.is_empty() { h.address() } else { h.name.clone() })).collect();
        let current = d.ssh.and_then(|id| hosts.iter().find(|(h, _)| *h == id)).map_or(t.db_direct.to_owned(), |(_, n)| format!("🔒  SSH  ·  {n}"));
        let mut via = div().flex().flex_col().gap(px(6.)).child(
            div().flex().child(pill(g, "db-via", &format!("{current}  ▾"), Kind::Plain, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(Editor::Db(e)) = &mut this.editor {
                    e.hosts_open = !e.hosts_open;
                }
                cx.notify();
            }))),
        );
        if e.hosts_open {
            let mut list = div().id("db-via-list").max_h(px(200.)).overflow_y_scroll().p(px(4.)).rounded(px(10.)).border_1().border_color(g.edge).flex().flex_col();
            for (k, (id, name)) in std::iter::once((None, t.db_direct.to_owned())).chain(hosts.into_iter().map(|(id, n)| (Some(id), format!("🔒  SSH  ·  {n}")))).enumerate() {
                let on = d.ssh == id;
                list = list.child(
                    div()
                        .id(("db-via", k))
                        .px(px(10.))
                        .py(px(5.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_size(px(13.))
                        .when(on, |d| d.bg(g.picked))
                        .hover(|s| s.bg(g.hover))
                        .child(name)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(Editor::Db(e)) = &mut this.editor {
                                e.draft.ssh = id;
                                e.hosts_open = false;
                                // The server is usually on the SSH host itself (another machine it reaches: typed after).
                                if id.is_some() {
                                    e.host.update(cx, |f, cx| f.set_text("127.0.0.1", cx));
                                }
                            }
                            cx.notify();
                        })),
                );
            }
            via = via.child(list);
        }
        body.push(line(g, t.db_via_ssh, via.into_any_element()));
        body.push(line(g, t.db_user, boxed(g, &e.user, false, false)));
        // The password, shown on demand.
        let toggle = if e.reveal { t.hide_password } else { t.show_password };
        body.push(line(
            g,
            t.db_password,
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().min_w_0().child(boxed(g, &e.password, false, false)))
                .child(pill(g, "db-reveal", toggle, Kind::Plain, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if let Some(Editor::Db(e)) = &mut this.editor {
                        e.reveal = !e.reveal;
                        let reveal = e.reveal;
                        e.password.update(cx, |f, cx| f.set_secret(!reveal, cx));
                    }
                    cx.notify();
                })))
                .into_any_element(),
        ));
        if mssql {
            let on = d.trust_cert;
            body.push(line(
                g,
                "",
                div()
                    .id("db-trust")
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .cursor_pointer()
                    .tooltip(super::tree::tooltip(t.db_trust_cert_hint))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(Editor::Db(e)) = &mut this.editor {
                            e.draft.trust_cert = !e.draft.trust_cert;
                        }
                        cx.notify();
                    }))
                    .child(div().mt(px(1.)).size(px(16.)).flex_none().rounded(px(5.)).border_1().border_color(g.edge).when(on, |d| d.bg(g.accent).text_color(g.on_accent).flex().items_center().justify_center().text_size(px(11.)).child("✓")))
                    .child(div().text_size(px(13.)).child(t.db_trust_cert))
                    .into_any_element(),
            ));
        }
        body.push(line(g, t.db_default_db, boxed(g, &e.database, false, false)));
        body.push(line(g, &capitalized(t.color), self.color_dots(g, d.color, false, cx)));

        // Test the connection with what is typed.
        let mut test = div().flex().items_start().gap(px(10.)).child(pill(g, "db-test", &format!("⚡  {}", t.db_test), Kind::Plain, e.testing.is_none()).when(e.testing.is_none(), |d| d.on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.test_db(window, cx)))));
        test = match (&e.testing, &e.tested) {
            (Some(_), _) => test.child(note(g.muted, t.db_testing)),
            (None, Some(Ok(v))) => test.child(div().pt(px(6.)).text_size(px(12.5)).text_color(colors::success()).child(format!("✓  {}", t.db_test_ok.replace("{v}", v)))),
            (None, Some(Err(err))) => {
                // A self-signed certificate refused: say what to tick.
                let cert = mssql && !d.trust_cert && err.to_lowercase().contains("certificat");
                let text = if cert {
                    format!("✗  {err}\n{}", t.db_cert_refused)
                } else if crate::db::refused(err) && d.ssh.is_none() {
                    format!("✗  {err}\n{}", t.db_refused_hint)
                } else {
                    format!("✗  {err}")
                };
                test.child(div().flex_1().min_w_0().pt(px(6.)).text_size(px(12.5)).text_color(colors::danger()).children(text.lines().map(|l| div().child(l.to_owned())).collect::<Vec<_>>()))
            }
            _ => test,
        };
        body.push(test.into_any_element());
        if let Some(err) = &e.error {
            body.push(div().text_size(px(13.)).text_color(colors::danger()).child(err.clone()).into_any_element());
        }
        let mut buttons = Vec::new();
        if !e.is_new {
            let id = d.id;
            buttons.push(
                pill(g, "db-delete", t.delete, Kind::Danger, true)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.close_editor(window, cx);
                        this.delete_db(id, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        buttons.push(div().flex_1().into_any_element());
        buttons.push(pill(g, "db-cancel", t.cancel, Kind::Plain, true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.close_editor(window, cx))).into_any_element());
        buttons.push(pill(g, "db-save", t.save, Kind::Accent, true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.save_db(window, cx))).into_any_element());
        (if e.is_new { t.db_new_connection } else { t.db_edit_connection }.to_owned(), body, buttons)
    }
}
