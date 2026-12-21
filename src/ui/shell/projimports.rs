//! Databases brought in from elsewhere: Local's (WP Engine's WordPress tool), each site's database
//! loaded into a server of Ronnie's under a name of its own; any .sql file loaded into a new database
//! (for a project or not); WAMP's taken over in one go. Their windows, the « + » of the island's
//! databases, the import of WAMP's under way there. As egui's (app/imports.rs, app/wamp.rs); the work
//! itself is in projdata.rs.

use gpui::{
    AnyElement, ClickEvent, Context, Entity, FontWeight, MouseButton, MouseDownEvent, Subscription,
    Window, div, prelude::*, px,
};
use uuid::Uuid;

use super::dbpage::{accent_button, chip, field_box};
use super::devpage::DevTool;
use super::panebar::{Entry, Menu, PaneAction};
use super::projdata::{Ended, server_for, servers};
use super::projpage::{bar, data, data_mut, modal};
use super::trackpage::{line, text};
use super::{Shared, Shell, with_alpha_hsla};
use crate::envs::Kind as Env;
use crate::projects::{self, Db, LocalSite};
use crate::ui::colors::{self, Glass};
use crate::ui::field::{Field, FieldEvent};

/// Local's sites: whether to bring in each one's database, and under which name.
pub(super) struct LocalDialog {
    sites: Vec<(LocalSite, bool, Entity<Field>)>,
    /// Each site's database as found on opening: read live from Local, else the file of its latest
    /// dump (looked for once: a closed port may take 200 ms).
    found: Vec<(bool, Option<String>)>,
    server: Option<Db>,
    _subs: Vec<Subscription>,
}

/// A .sql file to load: into which server, under which name, for which project.
pub(super) struct SqlDialog {
    path: std::path::PathBuf,
    server: Option<Db>,
    name: Entity<Field>,
    project: Option<Uuid>,
    _sub: Subscription,
}

/// The windows of the imports, in this window.
#[derive(Default)]
pub(super) struct Imports {
    pub(super) local: Option<LocalDialog>,
    pub(super) sql: Option<SqlDialog>,
    pub(super) error: Option<String>,
}

/// What a click asks.
#[derive(Clone, Debug)]
pub(super) enum ImportAct {
    Local,
    Sql,
    Wamp,
    LocalTick(usize),
    LocalServer(Db),
    SqlServer(Db),
    SqlProject(Option<Uuid>),
    Go,
    Close,
    InstallServer,
    /// Ronnie's server of a connection started or stopped by hand (the database view's bar).
    Server(Db, bool),
}

impl Shell {
    fn import_on(
        &self,
        act: ImportAct,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.import_act(act.clone(), window, cx);
        })
    }

    pub(super) fn import_act(
        &mut self,
        act: ImportAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = self.config.settings.language.strings();
        match act {
            ImportAct::Local => self.local_import_open(window, cx),
            ImportAct::Sql => self.sql_import_open(None, window, cx),
            ImportAct::Wamp => {
                if cx.global::<Shared>().read_only {
                    return;
                }
                let wamps = projects::wamp_data();
                if wamps.is_empty() {
                    self.errors.push(t.wamp_none.to_owned());
                } else {
                    let (d, waker) = data_mut(cx);
                    d.wamp_start(wamps, t, &waker);
                }
            }
            ImportAct::LocalTick(k) => {
                if let Some((_, on, _)) =
                    self.imports.local.as_mut().and_then(|d| d.sites.get_mut(k))
                {
                    *on = !*on;
                }
            }
            ImportAct::LocalServer(db) => {
                if let Some(d) = self.imports.local.as_mut() {
                    d.server = Some(db);
                }
            }
            ImportAct::SqlServer(db) => {
                if let Some(d) = self.imports.sql.as_mut() {
                    d.server = Some(db);
                }
            }
            ImportAct::SqlProject(id) => {
                if let Some(d) = self.imports.sql.as_mut() {
                    d.project = id;
                }
            }
            ImportAct::Go => self.import_go(cx),
            ImportAct::Close => {
                if data(cx).import.is_none() {
                    self.imports.local = None;
                    self.imports.sql = None;
                    window.focus(&self.focus);
                }
            }
            ImportAct::InstallServer => {
                self.imports.local = None;
                self.imports.sql = None;
                self.open_dev(Some(DevTool::Mysql), window, cx);
            }
            ImportAct::Server(db, start) => {
                if cx.global::<Shared>().read_only {
                    return;
                }
                let (d, waker) = data_mut(cx);
                if start {
                    d.db_start(db, &waker);
                } else {
                    d.db_stop(db, &waker);
                }
            }
        }
        cx.notify();
    }

    /// Local's sites listed, to pick the databases to bring in (an error if Local has none).
    fn local_import_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        if data(cx).import.is_some() || cx.global::<Shared>().read_only {
            return;
        }
        let sites = projects::local_sites();
        if sites.is_empty() {
            self.errors.push(t.local_none.to_owned());
            return;
        }
        let kind = sites.first().map_or(Env::Mysql, |s| s.db_kind);
        let found = sites
            .iter()
            .map(|site| {
                (
                    site.db_runs(),
                    site.dump().map(|d| {
                        d.file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    }),
                )
            })
            .collect();
        let mut subs = Vec::new();
        let sites = sites
            .into_iter()
            .map(|site| {
                let name = projects::database_name(&site.folder_name());
                let field = cx.new(|cx| {
                    let mut f = Field::new("", cx);
                    f.set_text(name, cx);
                    f
                });
                subs.push(cx.subscribe_in(
                    &field,
                    window,
                    |this, _, ev: &FieldEvent, window, cx| this.import_field(ev, window, cx),
                ));
                (site, true, field)
            })
            .collect();
        self.imports.error = None;
        self.imports.local = Some(LocalDialog {
            sites,
            found,
            server: server_for(kind),
            _subs: subs,
        });
    }

    /// A .sql file picked, then where to load it asked; `prefill`: the server, name and project a
    /// project's settings give.
    pub(super) fn sql_import_open(
        &mut self,
        prefill: Option<(Option<Db>, String, Uuid)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if data(cx).import.is_some() || cx.global::<Shared>().read_only {
            return;
        }
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    let file = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let stem = file.split('.').next().unwrap_or_default().to_owned();
                    let (server, name, project) = match prefill {
                        Some((server, name, id)) => (
                            server.or_else(|| servers().into_iter().next()),
                            name,
                            Some(id),
                        ),
                        None => (
                            servers().into_iter().next(),
                            projects::database_name(&stem),
                            None,
                        ),
                    };
                    let field = cx.new(|cx| {
                        let mut f = Field::new("", cx);
                        f.set_text(name, cx);
                        f
                    });
                    let sub =
                        cx.subscribe_in(&field, window, |this, _, ev: &FieldEvent, window, cx| {
                            this.import_field(ev, window, cx)
                        });
                    window.focus(&field.read(cx).focus.clone());
                    this.imports.error = None;
                    this.imports.sql = Some(SqlDialog {
                        path,
                        server,
                        name: field,
                        project,
                        _sub: sub,
                    });
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn import_field(&mut self, ev: &FieldEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            FieldEvent::Submit { .. } => self.import_act(ImportAct::Go, window, cx),
            FieldEvent::Cancel => self.import_act(ImportAct::Close, window, cx),
            _ => cx.notify(),
        }
    }

    /// The sites ticked brought in, or the .sql file loaded.
    fn import_go(&mut self, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        if data(cx).import.is_some() {
            return;
        }
        if let Some(dialog) = &self.imports.local {
            let Some(server) = dialog.server.clone() else {
                self.imports.error = Some(t.local_no_server.to_owned());
                return;
            };
            let sites: Vec<(LocalSite, String)> = dialog
                .sites
                .iter()
                .map(|(s, on, f)| (s, *on, f.read(cx).text().trim().to_owned()))
                .filter(|(_, on, name)| *on && !name.is_empty())
                .map(|(s, _, name)| (s.clone(), name))
                .collect();
            if sites.is_empty() {
                return;
            }
            self.imports.error = None;
            let (d, waker) = data_mut(cx);
            d.import_local(sites, server, t, &waker);
        } else if let Some(dialog) = &self.imports.sql {
            let Some(server) = dialog.server.clone() else {
                self.imports.error = Some(t.local_no_server.to_owned());
                return;
            };
            let name = dialog.name.read(cx).text().trim().to_owned();
            if name.is_empty() {
                return;
            }
            let (path, project) = (dialog.path.clone(), dialog.project);
            self.imports.error = None;
            let (d, waker) = data_mut(cx);
            d.import_sql(path, server, name, project, t, &waker);
        }
    }

    /// A connection to one of Ronnie's servers, made unless there is one.
    fn connection_to(&mut self, server: &Db, port: u16) {
        let exists = self.config.databases.iter().any(|c| {
            c.ssh.is_none()
                && c.port == port
                && matches!(c.host.as_str(), "127.0.0.1" | "localhost")
        });
        if !exists {
            let t = self.config.settings.language.strings();
            let mut connection = crate::config::DbConnection::new();
            connection.name = server.label(t.env_system);
            connection.host = "127.0.0.1".into();
            connection.port = port;
            connection.user = "root".into();
            self.config.databases.push(connection);
        }
    }

    /// An import's end: a connection to the server, a .sql's project set on its server, a notice.
    pub(super) fn databases_imported(
        &mut self,
        result: Result<Ended, String>,
        cx: &mut Context<Self>,
    ) {
        let t = self.config.settings.language.strings();
        let ended = match result {
            Ok(ended) => ended,
            Err(e) => {
                // Its window shows why; closed meanwhile, a notice does.
                if self.imports.local.is_some() || self.imports.sql.is_some() {
                    self.imports.error = Some(e);
                } else {
                    self.errors.push(e);
                }
                return;
            }
        };
        cx.global_mut::<Shared>().dev.refresh();
        match ended {
            Ended::Local {
                imported,
                failed,
                server,
                port,
            } => {
                if !imported.is_empty() {
                    self.connection_to(&server, port);
                }
                if failed.is_empty() {
                    self.imports.local = None;
                } else {
                    let lines: Vec<String> = failed
                        .iter()
                        .map(|(name, e)| format!("{name} : {e}"))
                        .collect();
                    self.imports.error = Some(lines.join("\n"));
                    // Those that went through unticked: trying again takes the others only.
                    if let Some(dialog) = &mut self.imports.local {
                        for (_, on, field) in &mut dialog.sites {
                            if imported.iter().any(|n| n == field.read(cx).text().trim()) {
                                *on = false;
                            }
                        }
                    }
                }
                if !imported.is_empty() {
                    let body = t
                        .local_done_body
                        .replace("{server}", &server.label(t.env_system));
                    self.notice(
                        true,
                        t.local_done.replace("{names}", &imported.join(", ")),
                        body,
                        None,
                        true,
                    );
                }
            }
            Ended::Sql {
                server,
                port,
                name,
                project,
            } => {
                self.imports.sql = None;
                self.connection_to(&server, port);
                if let Some(p) =
                    project.and_then(|id| self.config.projects.iter_mut().find(|p| p.id == id))
                {
                    p.db = Some(server.clone());
                }
                let body = t
                    .sql_done_body
                    .replace("{server}", &server.label(t.env_system));
                self.notice(true, t.sql_done.replace("{name}", &name), body, None, true);
            }
        }
    }

    /// WAMP's import's end: a connection to each server, the projects set on the server holding
    /// their database.
    pub(super) fn wamp_imported(
        &mut self,
        result: Result<Vec<(Db, u16)>, String>,
        cx: &mut Context<Self>,
    ) {
        let t = self.config.settings.language.strings();
        cx.global_mut::<Shared>().dev.refresh();
        let dbs = match result {
            Ok(dbs) => dbs,
            Err(e) => {
                self.errors.push(format!("{} : {e}", t.wamp_failed));
                return;
            }
        };
        for (db, port) in &dbs {
            let exists = self.config.databases.iter().any(|c| {
                c.ssh.is_none()
                    && c.port == *port
                    && matches!(c.host.as_str(), "127.0.0.1" | "localhost")
            });
            if !exists {
                let mut connection = crate::config::DbConnection::new();
                connection.name = format!("{} {}", db.kind.name(), db.version);
                connection.host = "127.0.0.1".into();
                connection.port = *port;
                connection.user = "root".into();
                self.config.databases.push(connection);
            }
        }
        let mut set = 0;
        for project in self.config.projects.iter_mut().filter(|p| p.db.is_none()) {
            let Some(name) = projects::detect(&project.path).database else {
                continue;
            };
            if let Some((db, _)) = dbs
                .iter()
                .find(|(db, _)| projects::holds_database(db, &name))
            {
                project.db = Some(db.clone());
                set += 1;
            }
        }
        let names = dbs
            .iter()
            .map(|(db, _)| db.label(t.env_system))
            .collect::<Vec<_>>()
            .join(", ");
        self.notice(
            true,
            t.wamp_done.replace("{names}", &names),
            t.wamp_done_body.replace("{n}", &set.to_string()),
            None,
            true,
        );
    }

    /// The « + » menu of the island's databases.
    pub(super) fn open_db_plus_menu(
        &mut self,
        at: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let t = self.config.settings.language.strings();
        let mut entries = vec![
            Entry::item_owned(t.db_new_connection.into(), PaneAction::NewDb),
            Entry::item_owned(
                t.new_group.into(),
                PaneAction::NewGroup(crate::config::GroupKind::Databases),
            ),
            Entry::Separator,
            Entry::item_owned(t.sql_import_menu.into(), PaneAction::Import(ImportAct::Sql)),
        ];
        if !projects::wamp_data().is_empty() {
            entries.push(Entry::item_owned(
                t.db_import_wamp.into(),
                PaneAction::Import(ImportAct::Wamp),
            ));
        }
        if projects::local_sites_file().is_some() {
            entries.push(Entry::item_owned(
                t.local_import_menu.into(),
                PaneAction::Import(ImportAct::Local),
            ));
        }
        self.menu = Some(Menu::new(at, entries));
        cx.notify();
    }

    /// Over the island's databases: their title and « + »; WAMP's import under way, or its button.
    pub(super) fn db_list_heading(&self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let head = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .pt(px(4.))
            .px(px(4.))
            .child(
                div()
                    .flex_1()
                    .text_size(px(11.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(g.muted)
                    .child(t.db_section.to_uppercase()),
            )
            .child(
                super::island::small_button(g, "db-list-plus", "plus").on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_db_plus_menu(ev.position, cx);
                    }),
                ),
            );
        let wamp = cx.global_mut::<Shared>().projects.wamp_state(t);
        let mut col = div().flex().flex_col().gap(px(6.)).child(head);
        if let Some((step, fraction, left)) = wamp {
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .p(px(10.))
                    .rounded(px(10.))
                    .bg(with_alpha_hsla(g.accent, 0.08))
                    .child(line(12., g.text, format!("…  {step}")))
                    .when_some(fraction, |d, f| {
                        d.child(bar(g, f, 230.)).when(!left.is_empty(), |d| {
                            d.child(text(11., g.muted, format!("{:.0} %  ·  {left}", f * 100.0)))
                        })
                    }),
            );
        } else if cx.global_mut::<Shared>().projects.wamp_to_import() {
            col = col.child(
                accent_button(g, "wamp-import", &format!("⇣  {}", t.wamp_import_button))
                    .flex()
                    .justify_center()
                    .tooltip(super::tree::tooltip(t.wamp_import_hint))
                    .on_click(self.import_on(ImportAct::Wamp, cx)),
            );
        }
        col.into_any_element()
    }

    /// The server of the database view's connection, if Ronnie's: started or stopped from its bar.
    pub(super) fn db_local_button(
        &self,
        conn: Uuid,
        g: &Glass,
        connected: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let t = self.config.settings.language.strings();
        let conn = self.config.databases.iter().find(|c| c.id == conn)?;
        let (db, state) = data(cx).local_db_of(conn, &self.config.projects)?;
        let name = db.label(t.env_system);
        use crate::dbview::LocalServer;
        match state {
            LocalServer::Stopped if !connected => Some(
                accent_button(
                    g,
                    "db-server-start",
                    &format!("▶  {}", t.db_server_start.replace("{name}", &name)),
                )
                .tooltip(super::tree::tooltip(t.db_server_start_tip))
                .on_click(self.import_on(ImportAct::Server(db, true), cx))
                .into_any_element(),
            ),
            LocalServer::Busy => Some(text(12., g.muted, format!("…  {name}")).into_any_element()),
            LocalServer::Running { manual: true } => Some(
                chip(g, "db-server-stop", &format!("■  {}", t.db_server_stop))
                    .tooltip(super::tree::tooltip(
                        t.db_server_stop_tip.replace("{name}", &name),
                    ))
                    .on_click(self.import_on(ImportAct::Server(db, false), cx))
                    .into_any_element(),
            ),
            _ => None,
        }
    }

    /// The window of an import, if one is open.
    pub(super) fn imports_layer(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.imports.local.is_none() && self.imports.sql.is_none() {
            return None;
        }
        let g = cx.global::<crate::ui::Look>().glass;
        let t = self.config.settings.language.strings();
        let running = cx.global_mut::<Shared>().projects.import_state(t);
        let all = servers();
        let error = self.imports.error.clone();
        let server_pick = |id: &'static str,
                           current: &Option<Db>,
                           local: bool,
                           cx: &mut Context<Self>|
         -> AnyElement {
            if all.is_empty() {
                return div()
                    .id(id)
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .text_color(g.accent)
                    .child(t.local_install_server)
                    .on_click(self.import_on(ImportAct::InstallServer, cx))
                    .into_any_element();
            }
            let label = current
                .as_ref()
                .map(|db| db.label(t.env_system))
                .unwrap_or_else(|| t.projects_db_none.to_owned());
            let entries: Vec<Entry> = all
                .iter()
                .map(|db| Entry::Item {
                    label: db.label(t.env_system),
                    hint: String::new(),
                    enabled: true,
                    action: PaneAction::Import(if local {
                        ImportAct::LocalServer(db.clone())
                    } else {
                        ImportAct::SqlServer(db.clone())
                    }),
                    checked: Some(current.as_ref() == Some(db)),
                    mono: false,
                })
                .collect();
            div()
                .id(id)
                .h(px(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(8.))
                .border_1()
                .border_color(g.edge)
                .bg(g.hover)
                .cursor_pointer()
                .text_size(px(12.5))
                .child(label)
                .child(crate::ui::icons::icon("chevron-down", 11., g.muted))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.menu = Some(Menu::new(ev.position, entries.clone()));
                        cx.notify();
                    }),
                )
                .into_any_element()
        };
        let progress = running.as_ref().map(|(step, fraction, left)| {
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(text(12.5, g.text, format!("…  {step}")))
                .when(*fraction > 0.0 && *fraction < 1.0, |d| {
                    d.child(bar(&g, *fraction, 440.))
                        .when(!left.is_empty(), |d| {
                            d.child(text(11.5, g.muted, left.clone()))
                        })
                })
        });
        let busy = running.is_some();
        let row = |label: &str, control: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .child(
                    div()
                        .w(px(120.))
                        .flex_none()
                        .child(text(13., g.muted, label.to_owned())),
                )
                .child(div().flex_1().min_w_0().child(control))
        };
        let (title, width, body, ready, go_label) = if let Some(dialog) = &self.imports.local {
            let n = dialog
                .sites
                .iter()
                .filter(|(_, on, f)| *on && !f.read(cx).text().trim().is_empty())
                .count();
            let mut list = div()
                .id("local-sites")
                .max_h(px(300.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(8.));
            for (k, (site, on, field)) in dialog.sites.iter().enumerate() {
                let (live, dump) = &dialog.found[k];
                let note = if *live {
                    t.local_db_live.to_owned()
                } else if let Some(dump) = dump {
                    t.local_db_dump.replace("{file}", dump)
                } else {
                    t.local_db_none.to_owned()
                };
                let warn = !*live && dump.is_none();
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .id(("local-tick", k))
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .flex_1()
                                        .min_w_0()
                                        .cursor_pointer()
                                        .child(super::dbpage::checkbox(&g, *on, false))
                                        .child(line(13.5, g.text, site.name.clone()))
                                        .when(!busy, |d| {
                                            d.on_click(self.import_on(ImportAct::LocalTick(k), cx))
                                        }),
                                )
                                .child(text(13., g.muted, "→"))
                                .child(div().w(px(170.)).when(!*on, |d| d.opacity(0.4)).child(
                                    field_box(&g, field.clone()).font_family(crate::ui::pane::mono_font()),
                                )),
                        )
                        .child(div().pl(px(22.)).child(text(
                            11.5,
                            if warn {
                                colors::hsla(cx.global::<crate::ui::Look>().theme.ansi[3])
                            } else {
                                g.muted
                            },
                            note,
                        ))),
                );
            }
            let server = dialog.server.clone();
            let body = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(text(13., g.muted, t.local_body))
                .child(list)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(text(13., g.muted, t.local_into))
                        .child(server_pick("local-server", &server, true, cx)),
                );
            let ready = n > 0 && server.is_some() && !busy;
            (
                t.local_title,
                540.,
                body,
                ready,
                t.local_go.replace("{n}", &n.to_string()),
            )
        } else {
            let dialog = self.imports.sql.as_ref()?;
            let projects: Vec<(Uuid, String)> = self
                .config
                .projects
                .iter()
                .map(|p| (p.id, p.name.clone()))
                .collect();
            let current = dialog
                .project
                .and_then(|id| projects.iter().find(|(p, _)| *p == id))
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| t.sql_no_project.to_owned());
            let mut entries = vec![Entry::Item {
                label: t.sql_no_project.to_owned(),
                hint: String::new(),
                enabled: true,
                action: PaneAction::Import(ImportAct::SqlProject(None)),
                checked: Some(dialog.project.is_none()),
                mono: false,
            }];
            entries.extend(projects.iter().map(|(id, n)| Entry::Item {
                label: n.clone(),
                hint: String::new(),
                enabled: true,
                action: PaneAction::Import(ImportAct::SqlProject(Some(*id))),
                checked: Some(dialog.project == Some(*id)),
                mono: false,
            }));
            let project_pick = div()
                .id("sql-project")
                .h(px(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(8.))
                .border_1()
                .border_color(g.edge)
                .bg(g.hover)
                .cursor_pointer()
                .text_size(px(12.5))
                .child(current)
                .child(crate::ui::icons::icon("chevron-down", 11., g.muted))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.menu = Some(Menu::new(ev.position, entries.clone()));
                        cx.notify();
                    }),
                );
            let server = dialog.server.clone();
            let body = div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(text(13., g.muted, t.sql_body))
                .child(row(
                    t.sql_file,
                    line(12., g.text, dialog.path.display().to_string())
                        .font_family(crate::ui::pane::mono_font())
                        .into_any_element(),
                ))
                .child(row(
                    t.sql_server,
                    server_pick("sql-server", &server, false, cx),
                ))
                .child(row(
                    t.sql_name,
                    div()
                        .w(px(240.))
                        .child(field_box(&g, dialog.name.clone()))
                        .into_any_element(),
                ))
                .child(row(
                    t.sql_project,
                    div().flex().child(project_pick).into_any_element(),
                ));
            let ready = !dialog.name.read(cx).text().trim().is_empty() && server.is_some() && !busy;
            (t.sql_title, 500., body, ready, t.sql_go.to_owned())
        };
        let body = body
            .when_some(error, |d, e| d.child(text(12.5, colors::danger(), e)))
            .children(progress)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .pt(px(4.))
                    .child(
                        accent_button(&g, "import-go", &go_label)
                            .when(!ready, |d| d.opacity(0.4))
                            .when(ready, |d| d.on_click(self.import_on(ImportAct::Go, cx))),
                    )
                    .child(
                        chip(&g, "import-cancel", t.cancel)
                            .when(busy, |d| d.opacity(0.4))
                            .on_click(self.import_on(ImportAct::Close, cx)),
                    ),
            );
        Some(modal(
            &g,
            "import-window",
            title.to_owned(),
            width,
            body.into_any_element(),
            super::projpage::ProjAct::ImportClose,
            cx,
        ))
    }
}
