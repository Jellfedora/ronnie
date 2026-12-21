//! The Dev page: its tools in the island (Node.js, PHP, nginx, MySQL, MariaDB, the mail catcher), and
//! for Node.js and the environments the versions installed and those published to install, side by side.
//! As egui's (app/dev.rs, app/envs.rs); the data is in devdata.rs, the mail catcher in mailpage.rs.

use gpui::{AnyElement, ClickEvent, Context, Entity, FontWeight, Hsla, SharedString, Subscription, Window, div, prelude::*, px, rgb};

use super::devdata::DevData;
use super::trackpage::{line, text};
use super::{Page, Shared, Shell, with_alpha_hsla};
use crate::envs::{self, Kind as Env};
use crate::i18n::Strings;
use crate::ui::colors::Glass;
use crate::ui::field::{Field, FieldEvent};
use crate::ui::icons::icon;

/// How many published Node.js versions the list shows at most (the filter finds the others).
const LIST_MAX: usize = 80;

/// A tool of the Dev page.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum DevTool {
    #[default]
    Node,
    Php,
    Nginx,
    Mysql,
    Mariadb,
    Mail,
}

impl DevTool {
    pub(super) const ALL: [DevTool; 6] = [DevTool::Node, DevTool::Php, DevTool::Nginx, DevTool::Mysql, DevTool::Mariadb, DevTool::Mail];

    pub(super) fn env(self) -> Option<Env> {
        match self {
            DevTool::Php => Some(Env::Php),
            DevTool::Nginx => Some(Env::Nginx),
            DevTool::Mysql => Some(Env::Mysql),
            DevTool::Mariadb => Some(Env::Mariadb),
            _ => None,
        }
    }
}

/// Node.js's green.
pub(super) fn node_green() -> Hsla {
    rgb(0x5fa04e).into()
}

pub(super) fn mail_blue() -> Hsla {
    rgb(0x4a90d9).into()
}

/// PHP's mauve, nginx's green, MySQL's blue, MariaDB's brown.
pub(super) fn env_color(kind: Env) -> Hsla {
    match kind {
        Env::Php => rgb(0x8892bf).into(),
        Env::Nginx => rgb(0x2fa05c).into(),
        Env::Mysql => rgb(0x3e8ec4).into(),
        Env::Mariadb => rgb(0xc48a5a).into(),
    }
}

pub(super) fn env_icon(kind: Env) -> &'static str {
    match kind {
        Env::Php => "php",
        Env::Nginx => "nginx",
        Env::Mysql | Env::Mariadb => "database",
    }
}

/// What a click asks.
#[derive(Clone)]
pub(super) enum DevAct {
    Tool(DevTool),
    /// Node.js's default for new terminals (None: the system's).
    Default(Option<String>),
    /// A version's delete clicked (a second click deletes).
    Delete(Option<Env>, String),
    /// Its folder shown.
    Folder(Option<Env>, String),
    InstallNode(String),
    InstallEnv(Env, envs::Release),
    Retry(Option<Env>),
    LtsOnly,
    CheckAgain,
}

/// The page's state in this window.
pub(super) struct DevUi {
    pub(super) tool: DevTool,
    filter: Entity<Field>,
    _filter_sub: Subscription,
    all: bool,
    confirm_delete: Option<(Option<Env>, String)>,
    pub(super) mail: Option<super::mailpage::MailUi>,
}

fn dev(cx: &gpui::App) -> &DevData {
    &cx.global::<Shared>().dev
}

pub(super) fn dev_mut(cx: &mut gpui::App) -> (&mut DevData, crate::waker::Waker) {
    let shared = cx.global_mut::<Shared>();
    let waker = shared.waker.clone();
    (&mut shared.dev, waker)
}

/// "LTS", "2 versions", for a row of the island.
fn count_note(n: usize, t: &Strings) -> Option<String> {
    (n > 0).then(|| if n == 1 { t.node_version_one.to_owned() } else { t.node_versions.replace("{n}", &n.to_string()) })
}

/// A small text button.
fn small(g: &Glass, id: impl Into<gpui::ElementId>, label: &str, color: Hsla) -> gpui::Stateful<gpui::Div> {
    div().id(id).h(px(24.)).px(px(8.)).rounded(px(5.)).flex().flex_none().items_center().cursor_pointer().text_size(px(12.)).text_color(color).hover(|s| s.bg(g.hover)).whitespace_nowrap().child(label.to_owned())
}

/// A bar `fraction` filled, its percentage on it.
fn progress(g: &Glass, fraction: f32, color: Hsla) -> gpui::Div {
    let f = fraction.clamp(0.0, 1.0);
    div()
        .relative()
        .w(px(110.))
        .h(px(16.))
        .flex_none()
        .rounded(px(4.))
        .bg(g.hover)
        .overflow_hidden()
        .child(div().h_full().bg(color).w(gpui::relative(f)))
        .child(div().absolute().top_0().left_0().size_full().flex().items_center().justify_center().text_size(px(10.5)).text_color(g.text).child(format!("{:.0} %", f * 100.0)))
}

impl Shell {
    pub(super) fn ensure_dev_ui(&mut self, cx: &mut Context<Self>) {
        if self.dev_ui.is_some() {
            return;
        }
        let t = self.config.settings.language.strings();
        let filter = cx.new(|cx| Field::new(t.node_filter_hint, cx));
        let sub = cx.subscribe(&filter, |_: &mut Self, _, _: &FieldEvent, cx| cx.notify());
        self.dev_ui = Some(DevUi { tool: DevTool::Node, filter, _filter_sub: sub, all: false, confirm_delete: None, mail: None });
    }

    /// The Dev page shown, on `tool`; the installed versions read again, the lists asked for.
    pub(super) fn open_dev(&mut self, tool: Option<DevTool>, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Some(Page::Notes) {
            cx.global_mut::<Shared>().notes.flush();
        }
        self.ensure_dev_ui(cx);
        let tool = match (tool, self.dev_ui.as_ref()) {
            (Some(tool), _) => tool,
            (None, Some(ui)) => ui.tool,
            (None, None) => DevTool::Node,
        };
        if let Some(ui) = self.dev_ui.as_mut() {
            ui.tool = tool;
            ui.confirm_delete = None;
        }
        let (d, waker) = dev_mut(cx);
        d.refresh();
        if let Some(kind) = tool.env() {
            d.fetch_env_if_needed(kind, &waker);
        }
        if tool == DevTool::Node && d.node_releases.as_ref().is_none_or(Result::is_err) && !d.node_fetching() {
            d.fetch_node(&waker);
        }
        self.page = Some(Page::Dev);
        window.focus(&self.focus);
        cx.notify();
    }

    /// The tool shown.
    pub(super) fn dev_tool(&self) -> DevTool {
        self.dev_ui.as_ref().map(|u| u.tool).unwrap_or_default()
    }

    /// What finished in the background (failures in a toast), the mail catcher started once. Each frame.
    pub(super) fn dev_poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let (running, port) = (self.config.settings.mail_running, self.config.settings.mail_port);
        let (d, waker) = dev_mut(cx);
        if !d.mail_started {
            d.mail_started = true;
            if running {
                d.mail_start(port, &waker);
            }
        }
        let (_, failed) = d.poll();
        for (kind, version, e) in failed {
            let what = match kind {
                Some(kind) => t.env_install_failed.replace("{name}", kind.name()).replace("{v}", &version),
                None => t.node_install_failed.replace("{v}", &version),
            };
            self.errors.push(format!("{what} : {e}"));
        }
        self.mail_poll(window, cx);
    }

    pub(super) fn dev_act(&mut self, act: DevAct, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            DevAct::Tool(tool) => self.open_dev(Some(tool), window, cx),
            DevAct::Default(v) => self.config.settings.node_default = v,
            DevAct::Delete(kind, version) => {
                let Some(ui) = self.dev_ui.as_mut() else { return };
                if ui.confirm_delete.as_ref() != Some(&(kind, version.clone())) {
                    ui.confirm_delete = Some((kind, version));
                } else {
                    ui.confirm_delete = None;
                    match kind {
                        None => self.uninstall_node(&version, cx),
                        Some(kind) => {
                            if let Err(e) = envs::uninstall(kind, &version) {
                                self.errors.push(format!("{e:#}"));
                            }
                            dev_mut(cx).0.refresh();
                        }
                    }
                }
            }
            DevAct::Folder(kind, version) => {
                let folder = match kind {
                    None => crate::node::bin_dir(&version).map(|p| if cfg!(windows) { p } else { p.parent().map(std::path::Path::to_path_buf).unwrap_or(p) }),
                    Some(kind) if version == envs::SYSTEM => {
                        let system = match kind {
                            Env::Nginx => envs::system_nginx(),
                            _ => envs::db_server(kind, envs::SYSTEM),
                        };
                        system.and_then(|p| p.parent().map(std::path::Path::to_path_buf))
                    }
                    Some(kind) => envs::dir(kind, &version),
                };
                if let Some(folder) = folder {
                    crate::config::open_folder(&folder);
                }
            }
            DevAct::InstallNode(v) => {
                let (d, waker) = dev_mut(cx);
                d.install_node(v, &waker);
            }
            DevAct::InstallEnv(kind, release) => {
                let (d, waker) = dev_mut(cx);
                d.install_env(kind, release, &waker);
            }
            DevAct::Retry(kind) => {
                let (d, waker) = dev_mut(cx);
                match kind {
                    None => d.fetch_node(&waker),
                    Some(kind) => d.fetch_env(kind, &waker),
                }
            }
            DevAct::LtsOnly => {
                if let Some(ui) = self.dev_ui.as_mut() {
                    ui.all = !ui.all;
                }
            }
            DevAct::CheckAgain => dev_mut(cx).0.refresh(),
        }
        cx.notify();
    }

    fn dev_on(&self, act: DevAct, cx: &Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.dev_act(act.clone(), window, cx);
        })
    }

    /// Deletes an installed Node.js: the open panes using it go back to the system's, and so do new
    /// terminals if it was their default.
    fn uninstall_node(&mut self, version: &str, cx: &mut Context<Self>) {
        if let Err(e) = crate::node::uninstall(version) {
            self.errors.push(format!("{e:#}"));
        }
        for tab in &mut self.tabs {
            let using: Vec<_> = tab.nodes.iter().filter(|(_, v)| *v == version).map(|(p, _)| *p).collect();
            for pane in using {
                tab.nodes.remove(&pane);
                if let Some(history) = tab.histories.get(&pane) {
                    crate::node::set_pane(*history, None);
                }
            }
        }
        if self.config.settings.node_default.as_deref() == Some(version) {
            self.config.settings.node_default = None;
        }
        dev_mut(cx).0.refresh();
    }

    /// The island's Dev: its tools, a row each (versions installed, the mail catcher's port or unread mails).
    pub(super) fn dev_island(&self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let d = dev(cx);
        let tool = (self.page == Some(Page::Dev)).then(|| self.dev_tool());
        let mut list = div().id("dev-island").flex().flex_col().gap(px(2.)).flex_1().min_h_0().overflow_y_scroll();
        for k in DevTool::ALL {
            let active = tool == Some(k);
            let (glyph, color, name, note): (&str, Hsla, &str, Option<(String, Hsla)>) = match k {
                DevTool::Node => ("hexagon", node_green(), "Node.js", count_note(d.node_installed.len(), t).map(|n| (n, g.muted))),
                DevTool::Mail => {
                    let unread = d.mail_unread();
                    let note = d.mail_running().map(|port| match unread {
                        0 => (t.mail_port_note.replace("{p}", &port.to_string()), g.muted),
                        n => (t.mail_unread.replace("{n}", &n.to_string()), g.accent),
                    });
                    ("mail", mail_blue(), t.mail_tool, note)
                }
                _ => {
                    let kind = k.env().unwrap_or(Env::Php);
                    (env_icon(kind), env_color(kind), kind.name(), count_note(d.env_installed(kind).len(), t).map(|n| (n, g.muted)))
                }
            };
            list = list.child(
                div()
                    .id(SharedString::from(format!("dev-tool-{}", k as u8)))
                    .h(px(36.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(g.picked))
                    .when(!active, |d| d.hover(|s| s.bg(g.hover)))
                    .child(icon(glyph, 15., color))
                    .child(text(13., if active { g.text } else { g.muted }, name).flex_1())
                    .when_some(note, |d, (n, c)| d.child(text(11.5, c, n)))
                    .on_click(self.dev_on(DevAct::Tool(k), cx)),
            );
        }
        div().flex().flex_col().flex_1().min_h_0().gap(px(4.)).child(div().flex().items_center().h(px(28.)).px(px(4.)).child(text(12., g.muted, t.cat_dev.to_uppercase()).font_weight(FontWeight::BOLD))).child(list).into_any_element()
    }

    /// The Dev page: the tool picked in the island.
    pub(super) fn dev_view(&mut self, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_dev_ui(cx);
        let t = self.config.settings.language.strings();
        let tool = self.dev_tool();
        if tool == DevTool::Mail {
            return self.mail_view(g, window, cx);
        }
        let (desc, kind) = match tool.env() {
            Some(kind) => (
                match kind {
                    Env::Php => t.env_php_desc,
                    Env::Nginx => t.env_nginx_desc,
                    Env::Mysql | Env::Mariadb => t.env_db_desc,
                },
                Some(kind),
            ),
            None => (t.node_where, None),
        };
        let (glyph, color, name) = match kind {
            Some(kind) => (env_icon(kind), env_color(kind), kind.name()),
            None => ("hexagon", node_green(), "Node.js"),
        };
        let installed = match kind {
            None => self.node_installed_list(g, cx),
            Some(kind) => self.env_installed_list(g, kind, cx),
        };
        let releases = match kind {
            None => self.node_releases_list(g, cx),
            Some(kind) => self.env_releases_list(g, kind, cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(24.))
            .child(text(12.5, with_alpha_hsla(g.muted, 0.9), desc))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(20.))
                    .rounded(px(14.))
                    .bg(with_alpha_hsla(g.hover, (g.hover.a * 0.6).max(0.03)))
                    .border_1()
                    .border_color(g.edge)
                    .child(div().flex().items_center().gap(px(10.)).child(icon(glyph, 18., color)).child(text(19., g.text, name)))
                    .child(div().flex_1().min_h_0().flex().gap(px(24.)).child(div().id("dev-installed").flex_1().min_w_0().flex().flex_col().gap(px(4.)).overflow_y_scroll().child(installed)).child(div().flex_1().min_w_0().flex().flex_col().gap(px(6.)).child(releases))),
            )
            .into_any_element()
    }

    fn version_row(&self, g: &Glass) -> gpui::Div {
        div().flex().items_center().gap(px(8.)).px(px(10.)).py(px(5.)).rounded(px(8.)).bg(with_alpha_hsla(g.base, 0.35))
    }

    fn delete_button(&self, g: &Glass, kind: Option<Env>, version: &str, cx: &Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let confirming = self.dev_ui.as_ref().and_then(|u| u.confirm_delete.as_ref()) == Some(&(kind, version.to_owned()));
        let danger = crate::ui::colors::danger();
        let id = SharedString::from(format!("dev-del-{version}"));
        let b = if confirming { small(g, id, t.node_confirm_delete, gpui::white()).bg(danger).hover(|s| s.opacity(0.85)) } else { small(g, id, t.delete, danger) };
        b.on_click(self.dev_on(DevAct::Delete(kind, version.to_owned()), cx)).into_any_element()
    }

    fn folder_button(&self, g: &Glass, kind: Option<Env>, version: &str, cx: &Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        super::dbpage::icon_button(g, SharedString::from(format!("dev-folder-{version}")), "folder", t.open_location).on_click(self.dev_on(DevAct::Folder(kind, version.to_owned()), cx)).into_any_element()
    }

    /// Node.js installed: default star, terminals using it, folder, delete (a second click confirms).
    fn node_installed_list(&self, g: &Glass, cx: &Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let d = dev(cx);
        let mut col = div().flex().flex_col().gap(px(4.)).child(heading(g, t.node_installed_title));
        if d.node_installed.is_empty() {
            return col.child(text(12.5, g.muted, t.node_none_installed)).into_any_element();
        }
        let lts_of = |v: &str| d.node_releases.as_ref().and_then(|r| r.as_ref().ok()).and_then(|r| r.iter().find(|x| x.version == v)).and_then(|x| x.lts.clone());
        for version in d.node_installed.clone() {
            let default = self.config.settings.node_default.as_deref() == Some(version.as_str());
            let panes = self.tabs.iter().flat_map(|t| t.nodes.values()).filter(|v| **v == version).count();
            let star = small(g, SharedString::from(format!("dev-star-{version}")), &format!("★ {}", t.node_default_short), if default { g.accent } else { with_alpha_hsla(g.muted, 0.7) })
                .when(default, |d| d.bg(g.picked))
                .tooltip(super::tree::tooltip(if default { t.node_unset_default } else { t.node_set_default }))
                .on_click(self.dev_on(DevAct::Default((!default).then(|| version.clone())), cx));
            col = col.child(
                self.version_row(g)
                    .child(text(13.5, g.text, version.clone()).font_family(crate::ui::pane::mono_font()))
                    .when_some(lts_of(&version), |d, lts| d.child(text(11., node_green(), format!("LTS {lts}"))))
                    .when(panes > 0, |d| d.child(text(11., g.muted, if panes == 1 { t.node_pane_one.to_owned() } else { t.node_panes.replace("{n}", &panes.to_string()) })))
                    .child(div().flex_1())
                    .child(star)
                    .child(self.folder_button(g, None, &version, cx))
                    .child(self.delete_button(g, None, &version, cx)),
            );
        }
        col.into_any_element()
    }

    /// The versions on nodejs.org: filter, LTS only, the newest LTS recommended, install buttons.
    fn node_releases_list(&self, g: &Glass, cx: &Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let Some(ui) = self.dev_ui.as_ref() else { return div().into_any_element() };
        let d = dev(cx);
        let filter = ui.filter.read(cx).text().trim().trim_start_matches('v').to_owned();
        let lts_only = !ui.all;
        let head = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(heading(g, t.node_available_title))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(div().w(px(160.)).child(super::dbpage::field_box(g, ui.filter.clone())))
                    .child(div().id("dev-lts").flex().items_center().gap(px(6.)).cursor_pointer().child(super::dbpage::checkbox(g, lts_only, false)).child(text(12.5, g.text, t.node_lts_only)).on_click(self.dev_on(DevAct::LtsOnly, cx))),
            );
        let body: AnyElement = match &d.node_releases {
            None => text(12.5, g.muted, t.node_loading).into_any_element(),
            Some(Err(e)) => div().flex().flex_col().gap(px(6.)).child(text(12.5, crate::ui::colors::danger(), e.clone())).child(div().flex().child(super::trackpage::quiet(g, "dev-retry", t.node_retry).on_click(self.dev_on(DevAct::Retry(None), cx)))).into_any_element(),
            Some(Ok(releases)) => {
                let newest_lts = releases.iter().find(|r| r.lts.is_some()).map(|r| r.version.clone());
                let shown: Vec<_> = releases.iter().filter(|r| (!lts_only || r.lts.is_some()) && (filter.is_empty() || r.version[1..].starts_with(&filter))).take(LIST_MAX).collect();
                if shown.is_empty() {
                    text(12.5, g.muted, t.node_no_match).into_any_element()
                } else {
                    let rows: Vec<AnyElement> = shown
                        .into_iter()
                        .map(|r| {
                            let installed = d.node_installed.contains(&r.version);
                            let right: AnyElement = match d.installing(None, &r.version) {
                                Some(p) if p.unpacking => text(11.5, g.muted, t.node_unpacking).into_any_element(),
                                Some(p) => progress(g, if p.total > 0 { p.received as f32 / p.total as f32 } else { 0.0 }, node_green()).into_any_element(),
                                None if installed => text(11.5, node_green(), format!("✓ {}", t.node_installed_badge)).into_any_element(),
                                None => super::trackpage::quiet(g, SharedString::from(format!("dev-install-{}", r.version)), &format!("↓  {}", t.node_do_install)).h(px(24.)).on_click(self.dev_on(DevAct::InstallNode(r.version.clone()), cx)).into_any_element(),
                            };
                            div()
                                .h(px(30.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(text(13., if installed { g.muted } else { g.text }, r.version.clone()).font_family(crate::ui::pane::mono_font()))
                                .when_some(r.lts.clone(), |d, lts| d.child(text(11., node_green(), lts)))
                                .when(newest_lts.as_deref() == Some(r.version.as_str()), |d| d.child(div().px(px(6.)).rounded(px(4.)).bg(node_green()).text_size(px(10.5)).text_color(gpui::white()).child(t.node_recommended)))
                                .child(div().flex_1())
                                .child(text(11., with_alpha_hsla(g.muted, 0.8), r.date.clone()))
                                .child(right)
                                .into_any_element()
                        })
                        .collect();
                    div().id("dev-releases").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().children(rows).into_any_element()
                }
            }
        };
        div().flex_1().min_h_0().flex().flex_col().gap(px(8.)).child(head).child(body).into_any_element()
    }

    /// How many projects run on `version` of `kind` (PHP, the databases: those set to it; nginx: all
    /// of them, on the newest).
    fn env_users(&self, kind: Env, version: &str, d: &DevData) -> usize {
        match kind {
            Env::Php => self.config.projects.iter().filter(|p| p.php_version().as_deref() == Some(version)).count(),
            Env::Nginx => {
                if d.env_installed(Env::Nginx).first().map(String::as_str) == Some(version) { self.config.projects.len() } else { 0 }
            }
            Env::Mysql | Env::Mariadb => self.config.projects.iter().filter(|p| p.db.as_ref().is_some_and(|db| db.kind == kind && db.version == version)).count(),
        }
    }

    /// An environment installed: the projects on each, its folder, delete (a second click confirms).
    fn env_installed_list(&self, g: &Glass, kind: Env, cx: &Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let d = dev(cx);
        let mut col = div().flex().flex_col().gap(px(4.)).child(heading(g, t.node_installed_title));
        let installed = d.env_installed(kind).to_vec();
        if installed.is_empty() {
            return col.child(text(12.5, g.muted, t.node_none_installed)).into_any_element();
        }
        for version in installed {
            let system = version == envs::SYSTEM;
            let users = self.env_users(kind, &version, d);
            col = col.child(
                self.version_row(g)
                    .child(text(13.5, g.text, if system { t.env_system.to_owned() } else { version.clone() }).font_family(crate::ui::pane::mono_font()))
                    .when(users > 0, |d| d.child(text(11., g.muted, if users == 1 { t.env_project_one.to_owned() } else { t.env_projects.replace("{n}", &users.to_string()) })))
                    .child(div().flex_1())
                    .child(self.folder_button(g, Some(kind), &version, cx))
                    .when(!system, |d| d.child(self.delete_button(g, Some(kind), &version, cx))),
            );
        }
        col.into_any_element()
    }

    /// An environment's versions published: install buttons, the progress of those under way.
    fn env_releases_list(&self, g: &Glass, kind: Env, cx: &Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let d = dev(cx);
        let mut col = div().flex_1().min_h_0().flex().flex_col().gap(px(8.)).child(heading(g, &t.env_available_title.replace("{source}", kind.source())));
        if let Some(how) = envs::system_only(kind) {
            // Nothing published for this machine: the system's, if it is there.
            let system = match kind {
                Env::Nginx => envs::system_nginx(),
                _ => envs::db_server(kind, envs::SYSTEM),
            };
            let found = match system {
                Some(p) => t.env_system_found.replace("{path}", &p.display().to_string()),
                None => t.env_system_missing.replace("{how}", how),
            };
            return col
                .child(text(12.5, g.muted, t.env_system_only.replace("{name}", kind.name())))
                .child(text(12.5, g.text, found.replace("{name}", kind.name())))
                .child(div().flex().child(super::trackpage::quiet(g, "dev-check-again", t.env_check_again).on_click(self.dev_on(DevAct::CheckAgain, cx))))
                .into_any_element();
        }
        let color = env_color(kind);
        col = match d.env_releases.get(&kind) {
            None => col.child(text(12.5, g.muted, t.node_loading)),
            Some(Err(e)) => col.child(text(12.5, crate::ui::colors::danger(), e.clone())).child(div().flex().child(super::trackpage::quiet(g, "dev-retry", t.node_retry).on_click(self.dev_on(DevAct::Retry(Some(kind)), cx)))),
            Some(Ok(releases)) => {
                let installed = d.env_installed(kind);
                let rows: Vec<AnyElement> = releases
                    .iter()
                    .map(|r| {
                        let done = installed.contains(&r.version);
                        let right: AnyElement = match d.installing(Some(kind), &r.version) {
                            Some(p) if p.unpacking => text(11.5, g.muted, t.node_unpacking).into_any_element(),
                            Some(p) => progress(g, if p.total > 0 { p.received as f32 / p.total as f32 } else { 0.0 }, color).into_any_element(),
                            None if done => text(11.5, color, format!("✓ {}", t.node_installed_badge)).into_any_element(),
                            None => super::trackpage::quiet(g, SharedString::from(format!("env-install-{}", r.version)), &format!("↓  {}", t.node_do_install)).h(px(24.)).on_click(self.dev_on(DevAct::InstallEnv(kind, r.clone()), cx)).into_any_element(),
                        };
                        div().h(px(30.)).flex_none().flex().items_center().gap(px(8.)).child(text(13., if done { g.muted } else { g.text }, r.version.clone()).font_family(crate::ui::pane::mono_font())).child(line(11., color, r.note.clone())).child(div().flex_1()).child(right).into_any_element()
                    })
                    .collect();
                col.child(div().id("env-releases").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().children(rows))
            }
        };
        col.into_any_element()
    }

    /// Development: the Dev page on a tool (RONNIE_GPUI_DEV: node, php, nginx, mysql, mariadb, mail,
    /// then `mail:<n>` the n-th mail open, `tab:<text|html|headers|source>`).
    pub(super) fn dev_steps(&mut self, steps: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut parts = steps.split(',').map(str::trim);
        let tool = match parts.next().unwrap_or("") {
            "php" => DevTool::Php,
            "nginx" => DevTool::Nginx,
            "mysql" => DevTool::Mysql,
            "mariadb" => DevTool::Mariadb,
            "mail" => DevTool::Mail,
            _ => DevTool::Node,
        };
        self.open_dev(Some(tool), window, cx);
        for step in parts {
            self.mail_step(step, window, cx);
        }
    }
}

fn heading(g: &Glass, s: &str) -> gpui::Div {
    div().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(g.muted).child(s.to_uppercase())
}
