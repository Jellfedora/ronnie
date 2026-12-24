//! The PHP projects' page (the dock's « php »): the projects in the island (their state, a menu each);
//! the page shows them as cards (each one's environment: PHP, nginx, its database), the one picked
//! started from its card, its settings below; a new WordPress, a project imported, the folder of the
//! projects picked. Its logs and the naming of a new group in windows of their own. As egui's
//! (app/projects.rs, app/projlogs.rs, app/xdebug.rs); the data is in projdata.rs, the imports of
//! databases in projimports.rs.

use std::time::{Duration, Instant, SystemTime};

use gpui::{
    AnyElement, ClickEvent, Context, Entity, FontWeight, Hsla, MouseButton, MouseDownEvent,
    ScrollHandle, SharedString, Subscription, Window, div, prelude::*, px, rgb,
};
use uuid::Uuid;

use super::dbpage::{accent_button, chip, field_box};
use super::devpage::{DevTool, env_color, env_icon};
use super::notices::Lead;
use super::panebar::{Entry, Menu, PaneAction};
use super::projdata::{Event, ProjData, SCAN_EVERY, State};
use super::trackpage::{line, text};
use super::{blocks, obsidian};
use super::{Page, Shared, Shell, glass_panel, with_alpha_hsla};
use crate::envs::{self, Kind as Env};
use crate::i18n::Strings;
use crate::projects::{self, Db, Grouping, Kind, Project, Sort, Start};
use crate::ui::colors::{self, Glass};
use crate::ui::field::{Field, FieldEvent};
use crate::ui::icons::icon;

/// How much of the end of a log is read.
const TAIL_BYTES: u64 = 256 * 1024;
/// A log shown is read again so often.
const READ_EVERY: Duration = Duration::from_secs(1);
/// A card's width at least (as many a row as fit).
const CARD_W: f32 = 280.0;
const GAP: f32 = 12.0;

fn running_green() -> Hsla {
    rgb(0x4cc26a).into()
}

fn starting_amber() -> Hsla {
    rgb(0xe0a83c).into()
}

/// The gold of a favorite's star.
fn star_gold() -> Hsla {
    rgb(0xf2c14e).into()
}

/// Which log of a project.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) enum Which {
    #[default]
    Site,
    Php,
    Requests,
}

/// The window of a project's logs: whose, which one, its end as last read.
pub(super) struct LogsView {
    id: Uuid,
    which: Which,
    text: String,
    read: Option<Instant>,
    scroll: ScrollHandle,
}

/// WordPress's versions to install, once fetched (or why they couldn't be).
type WpVersions = std::sync::Arc<std::sync::Mutex<Option<Result<Vec<String>, String>>>>;

/// What a new WordPress is made with, picked before it is.
pub(super) struct NewWordPress {
    name: Entity<Field>,
    /// WordPress's version (None: the newest, once the list is there).
    version: Option<String>,
    php: Option<String>,
    db: Option<Db>,
    versions: WpVersions,
}

/// A field of the page.
#[derive(Clone, Copy, PartialEq)]
enum FieldOf {
    Search,
    Name,
    Root,
    Group,
    WpName,
    GroupName,
}

/// The page's state in this window.
pub(super) struct ProjUi {
    /// The project whose card is picked, its settings shown.
    pub(super) selected: Option<Uuid>,
    search: Entity<Field>,
    /// The settings' fields, for the project they show; whether a change asks a restart.
    fields_for: Option<Uuid>,
    name: Option<Entity<Field>>,
    root: Option<Entity<Field>>,
    group: Option<Entity<Field>>,
    restart_due: bool,
    pub(super) new_wp: Option<NewWordPress>,
    /// A project whose new group is being named.
    new_group: Option<(Uuid, Entity<Field>)>,
    pub(super) logs: Option<LogsView>,
    scroll: ScrollHandle,
    subs: Vec<Subscription>,
    field_subs: Vec<Subscription>,
}

/// A list opened from a pill of the page.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Drop {
    Kind(Uuid),
    Php(Uuid),
    Db(Uuid),
    Group(Uuid),
    WpVersion,
    WpPhp,
    WpDb,
    Sort,
    Grouping,
}

/// What a click or a menu asks.
#[derive(Clone, Debug)]
pub(super) enum ProjAct {
    Select(Uuid),
    /// Opened in the browser (started first if it doesn't run).
    Open(Uuid),
    Start(Uuid),
    Stop(Uuid),
    Terminal(Uuid),
    Folder(Uuid),
    Settings(Uuid),
    Database(Uuid),
    Logs(Uuid),
    Cache(Uuid),
    Favorite(Uuid, bool),
    SetGroup(Uuid, String),
    NewGroup(Uuid),
    SetKind(Uuid, Kind),
    SetPhp(Uuid, String),
    SetDb(Uuid, Option<Db>),
    ImportSql(Uuid),
    Xdebug(Uuid, bool),
    EnvPage(DevTool),
    Import,
    PickDir,
    OpenDir,
    NewWordPress,
    WpCancel,
    WpCreate,
    WpVersion(String),
    WpPhp(String),
    WpDb(Db),
    SetSort(Sort),
    SetGrouping(Grouping),
    /// A title of the projects folded or unfolded (its key, see `fold_key`).
    Fold(String),
    ClearSearch,
    LogsShow(Which),
    LogsClear,
    LogsFolder,
    LogsClose,
    GroupCreate,
    GroupCancel,
    /// An import's window closed (see projimports.rs).
    ImportClose,
}

pub(super) fn data(cx: &gpui::App) -> &ProjData {
    &cx.global::<Shared>().projects
}

pub(super) fn data_mut(cx: &mut gpui::App) -> (&mut ProjData, crate::waker::Waker) {
    let shared = cx.global_mut::<Shared>();
    let waker = shared.waker.clone();
    (&mut shared.projects, waker)
}

/// The end of a file, from the start of a line: at most `TAIL_BYTES`.
fn tail(path: &std::path::Path) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let from = len.saturating_sub(TAIL_BYTES);
    if file.seek(SeekFrom::Start(from)).is_err() {
        return String::new();
    }
    let mut bytes = Vec::new();
    let _ = file.read_to_end(&mut bytes);
    let text = String::from_utf8_lossy(&bytes).into_owned();
    match (from > 0, text.find('\n')) {
        (true, Some(cut)) => text[cut + 1..].to_owned(),
        _ => text,
    }
}

/// Whether a line of a log tells of an error (not a notice nor a request answered well).
fn is_error(line: &str) -> bool {
    let lower = line.to_lowercase();
    [
        "fatal",
        "[error]",
        "[crit]",
        "[alert]",
        "[emerg]",
        "parse error",
        "uncaught",
        "php warning",
    ]
    .iter()
    .any(|w| lower.contains(w))
}

/// A project's log file.
fn log_path(project: &Project, which: Which) -> Option<std::path::PathBuf> {
    match which {
        Which::Site => projects::site_logs(project).ok().map(|(errors, _)| errors),
        Which::Requests => projects::site_logs(project)
            .ok()
            .map(|(_, requests)| requests),
        Which::Php => projects::php_log(&project.php_version()?).ok(),
    }
}

fn modified(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn sort_name(sort: Sort, t: &Strings) -> &'static str {
    match sort {
        Sort::Name => t.projects_sort_name,
        Sort::Kind => t.projects_sort_kind,
        Sort::Recent => t.projects_sort_recent,
        Sort::Running => t.projects_sort_running,
    }
}

/// The key a title of the projects is folded under, in `Settings::projects_folded`.
fn fold_key(grouping: Grouping, title: &str) -> String {
    let by = match grouping {
        Grouping::None => "none",
        Grouping::Kind => "kind",
        Grouping::Mine => "mine",
    };
    format!("{by}:{}", title.trim().to_lowercase())
}

fn grouping_name(grouping: Grouping, t: &Strings) -> &'static str {
    match grouping {
        Grouping::None => t.projects_group_none,
        Grouping::Kind => t.projects_group_kind,
        Grouping::Mine => t.projects_group_mine,
    }
}

/// A project's state as a dot: full when it runs (or failed), a ring otherwise.
fn state_dot(g: &Glass, state: State, size: f32) -> gpui::Div {
    let dot = div().size(px(size)).flex_none().rounded_full();
    match state {
        State::Running => dot.bg(running_green()),
        State::Failed => dot.bg(colors::danger()),
        State::Starting => dot.border_2().border_color(starting_amber()),
        State::Stopped => dot.border_1().border_color(with_alpha_hsla(g.muted, 0.7)),
    }
}

/// The light of a project's block: its state's, the theme's when it is stopped.
fn state_light(g: &Glass, state: State) -> Hsla {
    match state {
        State::Running => running_green(),
        State::Starting => starting_amber(),
        State::Failed => colors::danger(),
        State::Stopped => g.accent,
    }
}

/// The face of a block of stone `out` of its place, its top edge lit.
fn stone<T: Styled + ParentElement>(d: T, light: Hsla, lit: bool, out: f32) -> T {
    let shade = |home: u32, near: u32| obsidian::mix(crate::ui::colors::stone(home), crate::ui::colors::stone(near), out);
    let edge = if lit { 0.95 } else { 0.4 + 0.5 * out };
    d.relative()
        .rounded(px(blocks::RADIUS))
        .bg(gpui::linear_gradient(
            180.,
            gpui::linear_color_stop(shade(0x2a2633, 0x413b4c), 0.),
            gpui::linear_color_stop(shade(0x18151e, 0x26222e), 1.),
        ))
        .border_1()
        .border_color(with_alpha_hsla(gpui::white(), 0.08))
        .child(
            div()
                .absolute()
                .top(px(-1.))
                .left(px(blocks::RADIUS - 2.))
                .right(px(blocks::RADIUS - 2.))
                .h(px(1.5))
                .bg(with_alpha_hsla(light, edge)),
        )
}

/// A pill that opens a list.
fn pick(g: &Glass, id: impl Into<gpui::ElementId>, label: String) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(28.))
        .px(px(10.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .rounded(px(8.))
        .border_1()
        .border_color(g.edge)
        .bg(g.hover)
        .cursor_pointer()
        .text_size(px(12.5))
        .hover(|s| s.bg(g.picked))
        .whitespace_nowrap()
        .when(g.obsidian, |d| obsidian::raise(d.relative().border_0(), g.accent))
        .child(label)
        .child(icon("chevron-down", 11., g.muted))
}

/// A link-like text button.
fn link(g: &Glass, id: impl Into<gpui::ElementId>, label: &str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .cursor_pointer()
        .text_size(px(12.5))
        .text_color(g.accent)
        .hover(|s| s.underline())
        .whitespace_nowrap()
        .child(label.to_owned())
}

/// A square button of a card, its icon, a tip.
fn square(
    g: &Glass,
    id: impl Into<gpui::ElementId>,
    glyph: &'static str,
    tip: String,
) -> gpui::Stateful<gpui::Div> {
    let accent = g.accent;
    div()
        .id(id)
        .size(px(28.))
        .flex_none()
        .rounded(px(7.))
        .border_1()
        .border_color(g.edge)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(g.obsidian, |d| obsidian::raise(d.relative().border_0(), accent))
        .hover(move |s| s.bg(with_alpha_hsla(accent, if g.obsidian { 0.35 } else { 0.15 })))
        .tooltip(super::tree::tooltip(tip))
        .child(icon(glyph, 14., g.muted))
}

impl Shell {
    pub(super) fn ensure_proj_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.proj_ui.is_some() {
            return;
        }
        let t = self.config.settings.language.strings();
        let (search, sub) = self.proj_field(
            format!("🔍  {}", t.projects_search_hint),
            "",
            FieldOf::Search,
            window,
            cx,
        );
        self.proj_ui = Some(ProjUi {
            selected: None,
            search,
            fields_for: None,
            name: None,
            root: None,
            group: None,
            restart_due: false,
            new_wp: None,
            new_group: None,
            logs: None,
            scroll: ScrollHandle::new(),
            subs: vec![sub],
            field_subs: Vec::new(),
        });
    }

    fn proj_field(
        &mut self,
        placeholder: impl Into<SharedString>,
        value: &str,
        which: FieldOf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<Field>, Subscription) {
        let value = value.to_owned();
        let field = cx.new(|cx| {
            let mut f = Field::new(placeholder, cx);
            f.set_text(value, cx);
            f
        });
        let sub = cx.subscribe_in(
            &field,
            window,
            move |this, field, ev: &FieldEvent, window, cx| {
                this.proj_field_event(which, field, ev, window, cx)
            },
        );
        (field, sub)
    }

    fn proj_field_event(
        &mut self,
        which: FieldOf,
        field: &Entity<Field>,
        ev: &FieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = field.read(cx).text().to_owned();
        let Some(ui) = self.proj_ui.as_mut() else {
            return;
        };
        let id = ui.fields_for;
        match (which, ev) {
            (FieldOf::Search, FieldEvent::Cancel) => field.update(cx, |f, cx| f.set_text("", cx)),
            (FieldOf::Name | FieldOf::Root | FieldOf::Group, FieldEvent::Changed) => {
                let Some(p) =
                    id.and_then(|id| self.config.projects.iter_mut().find(|p| p.id == id))
                else {
                    return;
                };
                match which {
                    FieldOf::Name => p.name = text,
                    FieldOf::Root => p.root = text,
                    _ => p.group = text,
                }
                if which != FieldOf::Group {
                    ui.restart_due = true;
                }
            }
            (FieldOf::Name | FieldOf::Root, FieldEvent::Submit { .. }) => self.proj_restart_due(cx),
            (FieldOf::WpName, FieldEvent::Submit { .. }) => {
                return self.proj_act(ProjAct::WpCreate, window, cx);
            }
            (FieldOf::WpName, FieldEvent::Cancel) => {
                return self.proj_act(ProjAct::WpCancel, window, cx);
            }
            (FieldOf::GroupName, FieldEvent::Submit { .. }) => {
                return self.proj_act(ProjAct::GroupCreate, window, cx);
            }
            (FieldOf::GroupName, FieldEvent::Cancel) => {
                return self.proj_act(ProjAct::GroupCancel, window, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// The name or the root changed while it runs: started again with them.
    fn proj_restart_due(&mut self, cx: &mut Context<Self>) {
        let Some(ui) = self.proj_ui.as_mut() else {
            return;
        };
        let (due, id) = (std::mem::take(&mut ui.restart_due), ui.fields_for);
        if let (true, Some(id)) = (due, id)
            && data(cx).running.contains(&id)
        {
            let (d, waker) = data_mut(cx);
            d.restart(id, &waker);
        }
    }

    /// The settings' fields made for project `id` (another one's left, its changes applied).
    fn proj_fields_for(&mut self, id: Option<Uuid>, window: &mut Window, cx: &mut Context<Self>) {
        if self.proj_ui.as_ref().is_none_or(|u| u.fields_for == id) {
            return;
        }
        self.proj_restart_due(cx);
        let t = self.config.settings.language.strings();
        let project = id.and_then(|id| self.project(id).cloned());
        let mut subs = Vec::new();
        let (mut name, mut root, mut group) = (None, None, None);
        if let Some(p) = &project {
            let (f, s) = self.proj_field("", &p.name, FieldOf::Name, window, cx);
            name = Some(f);
            subs.push(s);
            let (f, s) = self.proj_field(t.projects_root_hint, &p.root, FieldOf::Root, window, cx);
            root = Some(f);
            subs.push(s);
            let (f, s) = self.proj_field(t.projects_no_group, &p.group, FieldOf::Group, window, cx);
            group = Some(f);
            subs.push(s);
        }
        if let Some(ui) = self.proj_ui.as_mut() {
            ui.fields_for = id;
            ui.name = name;
            ui.root = root;
            ui.group = group;
            ui.field_subs = subs;
        }
    }

    pub(super) fn project(&self, id: Uuid) -> Option<&Project> {
        self.config.projects.iter().find(|p| p.id == id)
    }

    fn proj_selected(&self) -> Option<Uuid> {
        self.proj_ui
            .as_ref()
            .and_then(|u| u.selected)
            .filter(|id| self.project(*id).is_some())
    }

    /// The folder of the projects: the one picked, or `Documents/Ronnie/Projets`.
    pub(super) fn projects_dir(&self) -> Option<std::path::PathBuf> {
        self.config
            .settings
            .projects_dir
            .clone()
            .or_else(projects::default_dir)
    }

    fn read_only(&self, cx: &gpui::App) -> bool {
        cx.global::<Shared>().read_only
    }

    fn installed(&self, kind: Env, cx: &gpui::App) -> Vec<String> {
        cx.global::<Shared>().dev.env_installed(kind).to_vec()
    }

    /// The page of the projects shown, on the one picked (or the first).
    pub(super) fn open_projects(
        &mut self,
        id: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page == Some(Page::Notes) {
            cx.global_mut::<Shared>().notes.flush();
        }
        self.ensure_proj_ui(window, cx);
        cx.global_mut::<Shared>().dev.refresh();
        data_mut(cx).0.scanned = None;
        self.projects_scan(cx);
        let first = self.config.projects.first().map(|p| p.id);
        if let Some(ui) = self.proj_ui.as_mut() {
            if id.is_some() {
                ui.selected = id;
            }
            if ui
                .selected
                .is_none_or(|id| !self.config.projects.iter().any(|p| p.id == id))
            {
                ui.selected = first;
            }
        }
        self.page = Some(Page::Projects);
        window.focus(&self.focus);
        cx.notify();
    }

    /// The folder of the projects read (every `SCAN_EVERY`, made if it is the usual one and missing):
    /// the projects are its folders only. A folder new in it becomes a project; the project of a
    /// folder gone from it leaves the list unless it runs.
    pub(super) fn projects_scan(&mut self, cx: &mut Context<Self>) {
        if self.read_only(cx) || data(cx).scanned.is_some_and(|at| at.elapsed() < SCAN_EVERY) {
            return;
        }
        data_mut(cx).0.scanned = Some(Instant::now());
        let Some(dir) = self.projects_dir() else {
            return;
        };
        if self.config.settings.projects_dir.is_none() && !dir.is_dir() {
            let _ = std::fs::create_dir_all(&dir);
        }
        let folders = projects::folders_in(&dir);
        let before = self.config.projects.len();
        let running = data(cx).running.clone();
        self.config
            .projects
            .retain(|p| folders.contains(&p.path) || running.contains(&p.id));
        let mut changed = self.config.projects.len() != before;
        for folder in folders {
            if !self.config.projects.iter().any(|p| p.path == folder) {
                self.config.projects.push(Project::of_folder(&folder));
                changed = true;
            }
        }
        if changed {
            self.config.projects.sort_by_key(|p| p.name.to_lowercase());
            cx.notify();
        }
    }

    /// Every second: the folder read again; the window drawn again while the logs are shown or
    /// something moves (a project starting…).
    pub(super) fn projects_tick(&mut self, cx: &mut Context<Self>) {
        self.projects_scan(cx);
        let logs = self.proj_ui.as_ref().is_some_and(|u| u.logs.is_some());
        if logs || (data(cx).moving() && (self.page == Some(Page::Projects) || self.island_shown)) {
            cx.notify();
        }
    }

    /// What ended in the background: a project started opens in the browser if asked, one that
    /// didn't says why; the imports' and the servers' ends. Each frame.
    pub(super) fn projects_poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let port = self.config.settings.projects_port;
        let events = data_mut(cx).0.poll();
        for event in events {
            match event {
                Event::Fixed(id) => {
                    if let Some(p) = self.project(id) {
                        let title = t.projects_address_fixed.replace("{name}", &p.name);
                        let body = t.projects_address_fixed_body.replace("{url}", &p.url(port));
                        self.notice(true, title, body, None, true);
                    }
                }
                Event::Started { id, open } => {
                    if let Some(p) = self.config.projects.iter_mut().find(|p| p.id == id) {
                        p.started = Some(chrono::Utc::now().timestamp());
                    }
                    if open {
                        self.project_open_site(id);
                    }
                }
                Event::Failed { id, error } => {
                    let name = self.project(id).map(|p| p.name.clone()).unwrap_or_default();
                    self.errors.push(format!(
                        "{} : {error}",
                        t.projects_start_failed.replace("{name}", &name)
                    ));
                }
                Event::Restart(id) => self.project_start(id, false, window, cx),
                Event::Imported(folder) => {
                    self.projects_scan(cx);
                    if let Some(id) = self
                        .config
                        .projects
                        .iter()
                        .find(|p| p.path == folder)
                        .map(|p| p.id)
                        && let Some(ui) = self.proj_ui.as_mut()
                    {
                        ui.selected = Some(id);
                    }
                }
                Event::ImportFailed(name, e) => self.errors.push(format!(
                    "{} : {e}",
                    t.projects_import_failed.replace("{name}", &name)
                )),
                // On the PHP and database picked, started and opened in the browser: on WordPress's
                // install page.
                Event::Created { folder, php, db } => {
                    self.projects_scan(cx);
                    if let Some(p) = self.config.projects.iter_mut().find(|p| p.path == folder) {
                        p.php = php.or(p.php.take());
                        p.db = Some(db);
                        let id = p.id;
                        if let Some(ui) = self.proj_ui.as_mut() {
                            ui.selected = Some(id);
                        }
                        self.project_start(id, true, window, cx);
                    }
                }
                Event::CreateFailed(name, e) => self.errors.push(format!(
                    "{} : {e}",
                    t.projects_wp_failed.replace("{name}", &name)
                )),
                Event::XdebugReady(id) => self.project_xdebug_set(id, true, cx),
                Event::XdebugFailed(e) => self
                    .errors
                    .push(format!("{} : {e}", t.projects_xdebug_failed)),
                Event::DbStarted(port) => self.db_reconnect_local(port, cx),
                Event::DbFailed(db, e) => self.errors.push(format!(
                    "{} : {e}",
                    t.db_server_failed
                        .replace("{name}", &db.label(t.env_system))
                )),
                Event::Databases(result) => self.databases_imported(result, cx),
                Event::Wamp(result) => self.wamp_imported(result, cx),
            }
        }
        if let Some(ui) = self.proj_ui.as_ref()
            && let Some(form) = &ui.new_wp
            && form.version.is_none()
        {
            let first = form
                .versions
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|r| r.as_ref().ok())
                .and_then(|l| l.first().cloned());
            if let Some(v) = first
                && let Some(form) = self.proj_ui.as_mut().and_then(|u| u.new_wp.as_mut())
            {
                form.version = Some(v);
            }
        }
        if self.page != Some(Page::Projects) && self.proj_ui.as_ref().is_some_and(|u| u.restart_due)
        {
            self.proj_restart_due(cx);
        }
    }

    /// The tabs of the connections to a local server started, connected again.
    pub(super) fn db_reconnect_local(&mut self, port: u16, cx: &mut Context<Self>) {
        let ids: Vec<Uuid> = self
            .config
            .databases
            .iter()
            .filter(|c| {
                c.ssh.is_none()
                    && c.port == port
                    && matches!(c.host.as_str(), "127.0.0.1" | "localhost")
            })
            .map(|c| c.id)
            .collect();
        let waker = cx.global::<Shared>().waker.clone();
        for tab in &mut self.tabs {
            if let (Some(id), Some(page)) = (tab.db, tab.db_page.as_mut())
                && ids.contains(&id)
                && page.core.closed()
            {
                page.core.reconnect(&waker);
            }
        }
    }

    /// Starts a project in the background (its PHP, nginx and database installed first, or the way
    /// to install them shown); `open`: in the browser once it runs.
    pub(super) fn project_start(
        &mut self,
        id: Uuid,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if data(cx).busy(id) || self.read_only(cx) {
            return;
        }
        let t = self.config.settings.language.strings();
        let Some(project) = self.project(id).cloned() else {
            return;
        };
        let Some(php) = project.php_version() else {
            self.errors.push(t.projects_no_php.to_owned());
            return self.open_dev(Some(DevTool::Php), window, cx);
        };
        let Some(nginx) = envs::installed(Env::Nginx).first().cloned() else {
            self.errors.push(match envs::system_only(Env::Nginx) {
                Some(how) => t
                    .env_system_missing
                    .replace("{name}", Env::Nginx.name())
                    .replace("{how}", how),
                None => t.projects_no_nginx.to_owned(),
            });
            return self.open_dev(Some(DevTool::Nginx), window, cx);
        };
        let db = project.db_server();
        if let (Some(wanted), None) = (&project.db, &db) {
            self.errors.push(
                t.projects_no_db
                    .replace("{name}", &wanted.label(t.env_system)),
            );
            return self.open_dev(
                Some(if wanted.kind == Env::Mariadb {
                    DevTool::Mariadb
                } else {
                    DevTool::Mysql
                }),
                window,
                cx,
            );
        }
        let start = Start {
            project,
            php,
            nginx,
            db,
            port: self.config.settings.projects_port,
            mail_port: self.config.settings.mail_port,
        };
        let (d, waker) = data_mut(cx);
        d.start(start, open, &waker);
        cx.notify();
    }

    fn project_open_site(&mut self, id: Uuid) {
        if let Some(project) = self.project(id) {
            crate::terminal::open_url(&project.url(self.config.settings.projects_port));
        }
    }

    /// A PrestaShop's or WordPress's cache emptied; a toast says whether there was one.
    fn project_clear_cache(&mut self, id: Uuid, cx: &gpui::App) {
        if self.read_only(cx) {
            return;
        }
        let Some(project) = self.project(id).cloned() else {
            return;
        };
        let t = self.config.settings.language.strings();
        // Nothing to empty isn't a failure: the same toast either way.
        let (title, body) = if projects::clear_cache(&project) {
            crate::log::info(&format!("{}: its cache emptied", project.name));
            (
                t.projects_cache_done.replace("{name}", &project.name),
                t.projects_cache_body.to_owned(),
            )
        } else {
            (
                t.projects_cache_none.replace("{name}", &project.name),
                String::new(),
            )
        };
        self.notice(true, title, body, None, true);
    }

    /// The database a project's folder names (its folder read once).
    fn project_database(&self, project: &Project, cx: &mut gpui::App) -> Option<String> {
        let d = &mut cx.global_mut::<Shared>().projects;
        d.found
            .entry(project.id)
            .or_insert_with(|| projects::detect(&project.path))
            .database
            .clone()
    }

    /// A project's database opened in Ronnie: the tab of its server (a connection made for it if
    /// there is none), the server started if it doesn't run, its database opened once connected.
    fn project_open_db(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(project) = self.project(id).cloned() else {
            return;
        };
        let Some(db) = project.db.clone() else { return };
        let Some((server, port)) = projects::local_servers()
            .into_iter()
            .find(|(d, _)| projects::same_data(d, &db))
        else {
            self.errors
                .push(t.projects_no_db.replace("{name}", &db.label(t.env_system)));
            return;
        };
        let local = |c: &crate::config::DbConnection| {
            c.ssh.is_none()
                && c.engine == crate::config::Engine::Mysql
                && c.port == port
                && matches!(c.host.as_str(), "127.0.0.1" | "localhost")
        };
        let conn_id = match self.config.databases.iter().find(|c| local(c)) {
            Some(c) => c.id,
            None => {
                let mut connection = crate::config::DbConnection::new();
                connection.name = server.label(t.env_system);
                connection.host = "127.0.0.1".into();
                connection.port = port;
                connection.user = "root".into();
                let id = connection.id;
                self.config.databases.push(connection);
                id
            }
        };
        if let Some(conn) = self
            .config
            .databases
            .iter()
            .find(|c| c.id == conn_id)
            .cloned()
            && matches!(
                data(cx).local_db_of(&conn, &self.config.projects),
                Some((_, crate::dbview::LocalServer::Stopped))
            )
        {
            let (d, waker) = data_mut(cx);
            d.db_start(server, &waker);
        }
        self.page = None;
        self.open_item(conn_id, window, cx);
        if let Some(name) = self.project_database(&project, cx)
            && let Some(tab) = self.tabs.iter().position(|t| t.db == Some(conn_id))
        {
            self.ensure_db_page(tab, cx);
            if let Some(page) = self.tabs[tab].db_page.as_mut() {
                page.core.show_database(name);
            }
        }
    }

    /// The window of a project's logs opened.
    fn project_logs_open(&mut self, id: Uuid) {
        if let Some(ui) = self.proj_ui.as_mut() {
            ui.logs = Some(LogsView {
                id,
                which: Which::Site,
                text: String::new(),
                read: None,
                scroll: ScrollHandle::new(),
            });
        }
    }

    /// Whether something came in a project's logs (its site's errors, its PHP's) since they were
    /// last shown, or since Ronnie started.
    fn project_logs_new(&self, project: &Project, cx: &gpui::App) -> bool {
        let d = data(cx);
        let seen = d
            .logs_seen
            .get(&project.id)
            .copied()
            .unwrap_or(d.logs_since);
        [Which::Site, Which::Php]
            .into_iter()
            .filter_map(|w| log_path(project, w))
            .filter_map(|p| modified(&p))
            .any(|at| at > seen)
    }

    /// Xdebug turned on or off for a project: downloaded first if its PHP version has none; the
    /// project restarted if it runs.
    fn project_xdebug_set(&mut self, id: Uuid, on: bool, cx: &mut Context<Self>) {
        let Some(php) = self.project(id).and_then(Project::php_version) else {
            return;
        };
        if on && !envs::has_xdebug(&php) {
            let (d, waker) = data_mut(cx);
            d.install_xdebug(id, php, &waker);
            return;
        }
        if let Some(project) = self.config.projects.iter_mut().find(|p| p.id == id) {
            project.xdebug = on;
        }
        let (d, waker) = data_mut(cx);
        d.restart(id, &waker);
    }

    /// The user's groups of projects, by name.
    fn project_groups(&self) -> Vec<String> {
        let mut groups: Vec<String> = self
            .config
            .projects
            .iter()
            .map(|p| p.group.trim().to_owned())
            .filter(|g| !g.is_empty())
            .collect();
        groups.sort_by_key(|g| g.to_lowercase());
        groups.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        groups
    }

    /// The projects as shown, sorted (the favorites first) under their titles (none when they
    /// aren't grouped); `search`: only those matching the page's search field.
    fn projects_shown(&self, search: bool, cx: &gpui::App) -> Vec<(Option<String>, Vec<Project>)> {
        let t = self.config.settings.language.strings();
        let d = data(cx);
        let query = if search {
            self.proj_ui
                .as_ref()
                .map(|u| u.search.read(cx).text().trim().to_lowercase())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let matches = |p: &Project| {
            query.is_empty() || {
                let label = d
                    .found
                    .get(&p.id)
                    .and_then(|f| f.label.clone())
                    .unwrap_or_default();
                [p.name.as_str(), &p.slug(), p.kind.name(), &label, &p.group]
                    .iter()
                    .any(|text| text.to_lowercase().contains(&query))
            }
        };
        let mut list: Vec<Project> = self
            .config
            .projects
            .iter()
            .filter(|p| matches(p))
            .cloned()
            .collect();
        let kind_rank = |p: &Project| Kind::ALL.iter().position(|k| *k == p.kind).unwrap_or(9);
        let not_running = |p: &Project| !(d.running.contains(&p.id) || d.busy(p.id));
        list.sort_by(|a, b| {
            let then = match self.config.settings.projects_sort {
                Sort::Name => std::cmp::Ordering::Equal,
                Sort::Kind => kind_rank(a).cmp(&kind_rank(b)),
                Sort::Recent => b.started.cmp(&a.started),
                Sort::Running => not_running(a).cmp(&not_running(b)),
            };
            b.favorite
                .cmp(&a.favorite)
                .then(then)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        match self.config.settings.projects_grouping {
            Grouping::None => vec![(None, list)],
            Grouping::Kind => Kind::ALL
                .iter()
                .map(|kind| {
                    (
                        Some(kind.name().to_owned()),
                        list.iter()
                            .filter(|p| p.kind == *kind)
                            .cloned()
                            .collect::<Vec<_>>(),
                    )
                })
                .filter(|(_, l)| !l.is_empty())
                .collect(),
            Grouping::Mine => {
                let mut sections: Vec<(Option<String>, Vec<Project>)> = self
                    .project_groups()
                    .into_iter()
                    .map(|g| {
                        let inside = list
                            .iter()
                            .filter(|p| p.group.trim().eq_ignore_ascii_case(&g))
                            .cloned()
                            .collect::<Vec<_>>();
                        (Some(g), inside)
                    })
                    .filter(|(_, l)| !l.is_empty())
                    .collect();
                let rest: Vec<Project> = list
                    .iter()
                    .filter(|p| p.group.trim().is_empty())
                    .cloned()
                    .collect();
                if !rest.is_empty() {
                    sections.push((Some(t.projects_no_group.to_owned()), rest));
                }
                sections
            }
        }
    }

    /// A project put in group `group` ("": none); shown grouped by the user's groups once it has one.
    fn project_set_group(&mut self, id: Uuid, group: &str, cx: &mut Context<Self>) {
        if let Some(project) = self.config.projects.iter_mut().find(|p| p.id == id) {
            project.group = group.trim().to_owned();
            if !project.group.is_empty() {
                self.config.settings.projects_grouping = Grouping::Mine;
            }
        }
        if let Some(ui) = self.proj_ui.as_ref()
            && ui.fields_for == Some(id)
            && let Some(field) = ui.group.clone()
        {
            let group = group.trim().to_owned();
            field.update(cx, |f, cx| f.set_text(group, cx));
        }
    }

    /// A setting of a project changed from the page: started again if it runs.
    fn project_change(
        &mut self,
        id: Uuid,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Project),
    ) {
        if let Some(project) = self.config.projects.iter_mut().find(|p| p.id == id) {
            change(project);
        }
        cx.global_mut::<Shared>().projects.found.remove(&id);
        let (d, waker) = data_mut(cx);
        d.restart(id, &waker);
    }

    pub(super) fn proj_act(&mut self, act: ProjAct, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_proj_ui(window, cx);
        let t = self.config.settings.language.strings();
        match act {
            ProjAct::Select(id) => {
                if let Some(ui) = self.proj_ui.as_mut() {
                    ui.selected = Some(id);
                }
            }
            ProjAct::Open(id) if data(cx).running.contains(&id) => self.project_open_site(id),
            ProjAct::Open(id) => self.project_start(id, true, window, cx),
            ProjAct::Start(id) => self.project_start(id, false, window, cx),
            ProjAct::Stop(id) => {
                let (d, waker) = data_mut(cx);
                d.stop(id, &waker);
            }
            ProjAct::Terminal(id) => {
                if let Some(path) = self.project(id).map(|p| p.path.clone()) {
                    self.page = None;
                    self.new_tab_in(Some(path), cx);
                    self.show(self.active, window, cx);
                }
            }
            ProjAct::Folder(id) => {
                if let Some(path) = self.project(id).map(|p| p.path.clone()) {
                    crate::config::open_folder(&path);
                }
            }
            ProjAct::Settings(id) => self.open_projects(Some(id), window, cx),
            ProjAct::Database(id) => self.project_open_db(id, window, cx),
            ProjAct::Logs(id) => self.project_logs_open(id),
            ProjAct::Cache(id) => self.project_clear_cache(id, cx),
            ProjAct::Favorite(id, on) => {
                if let Some(p) = self.config.projects.iter_mut().find(|p| p.id == id) {
                    p.favorite = on;
                }
            }
            ProjAct::SetGroup(id, group) => self.project_set_group(id, &group, cx),
            ProjAct::NewGroup(id) => {
                let (field, sub) = self.proj_field(
                    t.projects_group_name_hint,
                    "",
                    FieldOf::GroupName,
                    window,
                    cx,
                );
                window.focus(&field.read(cx).focus.clone());
                if let Some(ui) = self.proj_ui.as_mut() {
                    ui.new_group = Some((id, field));
                    ui.subs.push(sub);
                }
            }
            ProjAct::GroupCreate => {
                let Some((id, field)) = self.proj_ui.as_mut().and_then(|u| u.new_group.take())
                else {
                    return;
                };
                let name = field.read(cx).text().trim().to_owned();
                if name.is_empty() {
                    if let Some(ui) = self.proj_ui.as_mut() {
                        ui.new_group = Some((id, field));
                    }
                    return;
                }
                self.project_set_group(id, &name, cx);
                window.focus(&self.focus);
            }
            ProjAct::GroupCancel => {
                if let Some(ui) = self.proj_ui.as_mut() {
                    ui.new_group = None;
                }
                window.focus(&self.focus);
            }
            ProjAct::SetKind(id, kind) => self.project_change(id, cx, |p| p.kind = kind),
            ProjAct::SetPhp(id, v) => self.project_change(id, cx, |p| p.php = Some(v)),
            ProjAct::SetDb(id, db) => self.project_change(id, cx, |p| p.db = db),
            ProjAct::ImportSql(id) => {
                if let Some(project) = self.project(id).cloned() {
                    let name = self
                        .project_database(&project, cx)
                        .unwrap_or_else(|| projects::database_name(&project.name));
                    self.sql_import_open(Some((project.db.clone(), name, id)), window, cx);
                }
            }
            ProjAct::Xdebug(id, on) => self.project_xdebug_set(id, on, cx),
            ProjAct::EnvPage(tool) => self.open_dev(Some(tool), window, cx),
            ProjAct::Import => self.projects_import(cx),
            ProjAct::PickDir => self.projects_pick_dir(cx),
            ProjAct::OpenDir => {
                if let Some(dir) = self.projects_dir() {
                    let _ = std::fs::create_dir_all(&dir);
                    crate::config::open_folder(&dir);
                }
            }
            ProjAct::NewWordPress => {
                if self.read_only(cx) || self.proj_ui.as_ref().is_some_and(|u| u.new_wp.is_some()) {
                    return;
                }
                let versions = std::sync::Arc::new(std::sync::Mutex::new(None));
                let (slot, waker) = (versions.clone(), cx.global::<Shared>().waker.clone());
                let _ = std::thread::Builder::new()
                    .name("wordpress-versions".into())
                    .spawn(move || {
                        *slot.lock().unwrap() =
                            Some(projects::wordpress_versions().map_err(|e| format!("{e:#}")));
                        waker.request_repaint();
                    });
                let php = self.installed(Env::Php, cx).first().cloned();
                let (name, sub) = self.proj_field("mon-site", "", FieldOf::WpName, window, cx);
                window.focus(&name.read(cx).focus.clone());
                if let Some(ui) = self.proj_ui.as_mut() {
                    ui.new_wp = Some(NewWordPress {
                        name,
                        version: None,
                        php,
                        db: projects::newest_db(),
                        versions,
                    });
                    ui.subs.push(sub);
                }
            }
            ProjAct::WpCancel => {
                if let Some(ui) = self.proj_ui.as_mut() {
                    ui.new_wp = None;
                }
                window.focus(&self.focus);
            }
            ProjAct::WpCreate => self.projects_new_wordpress(window, cx),
            ProjAct::WpVersion(v) => {
                if let Some(form) = self.proj_ui.as_mut().and_then(|u| u.new_wp.as_mut()) {
                    form.version = Some(v);
                }
            }
            ProjAct::WpPhp(v) => {
                if let Some(form) = self.proj_ui.as_mut().and_then(|u| u.new_wp.as_mut()) {
                    form.php = Some(v);
                }
            }
            ProjAct::WpDb(db) => {
                if let Some(form) = self.proj_ui.as_mut().and_then(|u| u.new_wp.as_mut()) {
                    form.db = Some(db);
                }
            }
            ProjAct::SetSort(sort) => self.config.settings.projects_sort = sort,
            ProjAct::SetGrouping(grouping) => self.config.settings.projects_grouping = grouping,
            ProjAct::Fold(key) => {
                let folded = &mut self.config.settings.projects_folded;
                if !folded.remove(&key) {
                    folded.insert(key);
                }
            }
            ProjAct::ClearSearch => {
                if let Some(field) = self.proj_ui.as_ref().map(|u| u.search.clone()) {
                    field.update(cx, |f, cx| f.set_text("", cx));
                }
            }
            ProjAct::LogsShow(which) => {
                if let Some(view) = self.proj_ui.as_mut().and_then(|u| u.logs.as_mut()) {
                    view.which = which;
                    view.read = None;
                }
            }
            ProjAct::LogsClear => {
                let Some(view) = self.proj_ui.as_ref().and_then(|u| u.logs.as_ref()) else {
                    return;
                };
                let (id, which) = (view.id, view.which);
                // Emptied, not removed: nginx and PHP keep writing in it.
                if let Some(path) = self.project(id).and_then(|p| log_path(p, which)) {
                    let _ = std::fs::OpenOptions::new()
                        .write(true)
                        .truncate(true)
                        .open(path);
                }
                if let Some(view) = self.proj_ui.as_mut().and_then(|u| u.logs.as_mut()) {
                    view.read = None;
                }
            }
            ProjAct::LogsFolder => {
                if let Ok(logs) = projects::logs_dir() {
                    let _ = std::fs::create_dir_all(&logs);
                    crate::config::open_folder(&logs);
                }
            }
            ProjAct::ImportClose => {
                return self.import_act(super::projimports::ImportAct::Close, window, cx);
            }
            ProjAct::LogsClose => {
                if let Some(ui) = self.proj_ui.as_mut() {
                    ui.logs = None;
                }
            }
        }
        cx.notify();
    }

    fn proj_on(
        &self,
        act: ProjAct,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.proj_act(act.clone(), window, cx);
        })
    }

    /// A list of the page opened under the pointer.
    fn proj_drop_on(
        &self,
        drop: Drop,
        cx: &Context<Self>,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.proj_drop(drop, ev.position, cx);
        })
    }

    fn proj_drop(&mut self, drop: Drop, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let item = |label: String, on: bool, act: ProjAct| Entry::Item {
            label,
            hint: String::new(),
            enabled: true,
            action: PaneAction::Proj(act),
            checked: Some(on),
            mono: false,
        };
        let servers = super::projdata::servers();
        let php = self.installed(Env::Php, cx);
        let mut entries = Vec::new();
        match drop {
            Drop::Kind(id) => {
                let current = self.project(id).map(|p| p.kind);
                entries = Kind::ALL
                    .into_iter()
                    .map(|k| {
                        item(
                            k.name().to_owned(),
                            current == Some(k),
                            ProjAct::SetKind(id, k),
                        )
                    })
                    .collect();
            }
            Drop::Php(id) => {
                let current = self.project(id).and_then(Project::php_version);
                entries = php
                    .iter()
                    .map(|v| {
                        item(
                            v.clone(),
                            current.as_deref() == Some(v.as_str()),
                            ProjAct::SetPhp(id, v.clone()),
                        )
                    })
                    .collect();
            }
            Drop::Db(id) => {
                let current = self.project(id).and_then(|p| p.db.clone());
                entries.push(item(
                    t.projects_db_none.to_owned(),
                    current.is_none(),
                    ProjAct::SetDb(id, None),
                ));
                entries.extend(servers.iter().map(|db| {
                    item(
                        db.label(t.env_system),
                        current.as_ref() == Some(db),
                        ProjAct::SetDb(id, Some(db.clone())),
                    )
                }));
            }
            Drop::Group(id) => {
                let current = self
                    .project(id)
                    .map(|p| p.group.trim().to_owned())
                    .unwrap_or_default();
                let groups = self.project_groups();
                entries = groups
                    .iter()
                    .map(|g| {
                        item(
                            g.clone(),
                            current.eq_ignore_ascii_case(g),
                            ProjAct::SetGroup(id, g.clone()),
                        )
                    })
                    .collect();
                if !current.is_empty() {
                    entries.push(Entry::item_owned(
                        t.projects_no_group.to_owned(),
                        PaneAction::Proj(ProjAct::SetGroup(id, String::new())),
                    ));
                }
                if !groups.is_empty() {
                    entries.push(Entry::Separator);
                }
                entries.push(Entry::item_owned(
                    t.projects_group_new.to_owned(),
                    PaneAction::Proj(ProjAct::NewGroup(id)),
                ));
            }
            Drop::WpVersion => {
                let Some(form) = self.proj_ui.as_ref().and_then(|u| u.new_wp.as_ref()) else {
                    return;
                };
                let list = form
                    .versions
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|r| r.as_ref().ok())
                    .cloned()
                    .unwrap_or_default();
                entries = list
                    .iter()
                    .enumerate()
                    .map(|(k, v)| {
                        item(
                            if k == 0 {
                                format!("{v}  ({})", t.projects_wp_latest)
                            } else {
                                v.clone()
                            },
                            form.version.as_deref() == Some(v.as_str()),
                            ProjAct::WpVersion(v.clone()),
                        )
                    })
                    .collect();
            }
            Drop::WpPhp => {
                let Some(form) = self.proj_ui.as_ref().and_then(|u| u.new_wp.as_ref()) else {
                    return;
                };
                entries = php
                    .iter()
                    .map(|v| {
                        item(
                            v.clone(),
                            form.php.as_deref() == Some(v.as_str()),
                            ProjAct::WpPhp(v.clone()),
                        )
                    })
                    .collect();
            }
            Drop::WpDb => {
                let Some(form) = self.proj_ui.as_ref().and_then(|u| u.new_wp.as_ref()) else {
                    return;
                };
                entries = servers
                    .iter()
                    .map(|db| {
                        item(
                            db.label(t.env_system),
                            form.db.as_ref() == Some(db),
                            ProjAct::WpDb(db.clone()),
                        )
                    })
                    .collect();
            }
            Drop::Sort => {
                entries = Sort::ALL
                    .into_iter()
                    .map(|s| {
                        item(
                            sort_name(s, t).to_owned(),
                            self.config.settings.projects_sort == s,
                            ProjAct::SetSort(s),
                        )
                    })
                    .collect()
            }
            Drop::Grouping => {
                entries = Grouping::ALL
                    .into_iter()
                    .map(|g| {
                        item(
                            grouping_name(g, t).to_owned(),
                            self.config.settings.projects_grouping == g,
                            ProjAct::SetGrouping(g),
                        )
                    })
                    .collect()
            }
        }
        if entries.is_empty() {
            entries.push(Entry::Note(t.projects_php_none.to_owned()));
        }
        self.menu = Some(Menu::new(at, entries));
        cx.notify();
    }

    /// The menu of a project (its row in the island, its card).
    fn project_menu(
        &mut self,
        id: Uuid,
        card: bool,
        at: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let t = self.config.settings.language.strings();
        let Some(project) = self.project(id).cloned() else {
            return;
        };
        let state = data(cx).state(id);
        let item =
            |label: &str, act: ProjAct| Entry::item_owned(label.to_owned(), PaneAction::Proj(act));
        let groups = self.project_groups();
        let mut group_entries: Vec<Entry> = groups
            .iter()
            .map(|g| Entry::Item {
                label: g.clone(),
                hint: String::new(),
                enabled: true,
                action: PaneAction::Proj(ProjAct::SetGroup(id, g.clone())),
                checked: Some(project.group.trim().eq_ignore_ascii_case(g)),
                mono: false,
            })
            .collect();
        if !project.group.is_empty() {
            group_entries.push(item(
                t.projects_no_group,
                ProjAct::SetGroup(id, String::new()),
            ));
        }
        if !groups.is_empty() {
            group_entries.push(Entry::Separator);
        }
        group_entries.push(item(t.projects_group_new, ProjAct::NewGroup(id)));
        let mut entries = vec![
            item(
                if project.favorite {
                    t.projects_unfavorite
                } else {
                    t.projects_favorite
                },
                ProjAct::Favorite(id, !project.favorite),
            ),
            Entry::Sub {
                label: t.projects_group.to_owned(),
                entries: group_entries,
            },
            Entry::Separator,
            item(t.projects_open_site, ProjAct::Open(id)),
        ];
        if state == State::Running {
            entries.push(item(t.projects_stop, ProjAct::Stop(id)));
        } else if state != State::Starting && !card {
            entries.push(item(t.projects_start, ProjAct::Start(id)));
        }
        entries.push(Entry::Separator);
        entries.push(item(t.projects_terminal, ProjAct::Terminal(id)));
        entries.push(item(t.projects_folder, ProjAct::Folder(id)));
        if card {
            entries.push(item(t.projects_logs_tip, ProjAct::Logs(id)));
        }
        if projects::has_cache(project.kind) {
            entries.push(item(t.projects_cache, ProjAct::Cache(id)));
        }
        if project.db.is_some() {
            entries.push(item(t.projects_open_db, ProjAct::Database(id)));
        }
        if !card {
            entries.push(item(t.projects_settings, ProjAct::Settings(id)));
        }
        self.menu = Some(Menu::new(at, entries));
        cx.notify();
    }

    /// A project from elsewhere (WAMP's `www`…) picked, copied into the folder of the projects in the
    /// background; the original stays where it is.
    fn projects_import(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.projects_dir() else {
            return;
        };
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                // Already in it: only shown.
                if folder.parent() != Some(dir.as_path()) {
                    let (d, waker) = data_mut(cx);
                    d.import_folder(folder, dir, &waker);
                }
                this.page = Some(Page::Projects);
                cx.notify();
            });
        })
        .detach();
    }

    /// The folder of the projects picked (anywhere on the computer): its folders become the projects.
    fn projects_pick_dir(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.config.settings.projects_dir = Some(folder);
                data_mut(cx).0.scanned = None;
                this.projects_scan(cx);
                this.page = Some(Page::Projects);
                cx.notify();
            });
        })
        .detach();
    }

    /// A new WordPress made in the background, as picked in its form: then started, its install page
    /// opened.
    fn projects_new_wordpress(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(form) = self.proj_ui.as_ref().and_then(|u| u.new_wp.as_ref()) else {
            return;
        };
        let name = form.name.read(cx).text().trim().to_owned();
        let (version, php, db) = (form.version.clone(), form.php.clone(), form.db.clone());
        let Some(dir) = self.projects_dir() else {
            return;
        };
        let Some(version) = version else { return };
        if self.read_only(cx) || data(cx).creating.iter().any(|c| c.name == name) {
            return;
        }
        if !projects::valid_site_name(&name) || dir.join(&name).exists() {
            self.errors
                .push(t.projects_wp_bad_name.replace("{name}", &name));
            return;
        }
        let Some(db) = db else {
            self.errors.push(t.projects_wp_no_db.to_owned());
            return self.open_dev(Some(DevTool::Mysql), window, cx);
        };
        let french = self.config.settings.language == crate::i18n::Lang::Fr;
        let (d, waker) = data_mut(cx);
        d.new_wordpress(dir, name, version, php, db, french, &waker);
        if let Some(ui) = self.proj_ui.as_mut() {
            ui.new_wp = None;
        }
        window.focus(&self.focus);
    }

    /// The island's projects: one a row, their state; + imports one, the folder icon picks the folder.
    pub(super) fn projects_island(&self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let selected = (self.page == Some(Page::Projects))
            .then(|| self.proj_selected())
            .flatten();
        let port = self.config.settings.projects_port;
        let dir_tip = match self.projects_dir() {
            Some(dir) => t.projects_dir.replace("{path}", &dir.display().to_string()),
            None => t.projects_dir_pick.to_owned(),
        };
        let head = div()
            .flex()
            .items_center()
            .h(px(28.))
            .px(px(4.))
            .gap(px(2.))
            .child(
                text(12., g.muted, t.cat_projects.to_uppercase())
                    .font_weight(FontWeight::BOLD)
                    .flex_1()
                    .min_w_0(),
            )
            .child(
                super::island::small_button(g, "proj-dir", "folder")
                    .tooltip(super::tree::tooltip(dir_tip))
                    .on_click(self.proj_on(ProjAct::PickDir, cx)),
            )
            .child(
                super::island::small_button(g, "proj-import", "plus")
                    .tooltip(super::tree::tooltip(t.projects_import_hint))
                    .on_click(self.proj_on(ProjAct::Import, cx)),
            );
        let mut list = div()
            .id("proj-island")
            .flex()
            .flex_col()
            .gap(px(2.))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if self.config.projects.is_empty() {
            list = list.child(div().px(px(8.)).py(px(4.)).child(text(
                12.,
                g.muted,
                t.projects_empty_short,
            )));
        }
        let d = data(cx);
        let grouping = self.config.settings.projects_grouping;
        for (title, projects) in self.projects_shown(false, cx) {
            let mut folded = false;
            if let Some(title) = title {
                let key = fold_key(grouping, &title);
                folded = self.config.settings.projects_folded.contains(&key);
                let dim = with_alpha_hsla(g.muted, 0.8);
                list = list.child(
                    div()
                        .id(SharedString::from(format!("proj-fold-{key}")))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .mt(px(6.))
                        .px(px(8.))
                        .py(px(2.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(g.hover))
                        .child(icon(
                            if folded {
                                "chevron-right"
                            } else {
                                "chevron-down"
                            },
                            10.,
                            dim,
                        ))
                        .child(text(10.5, dim, title.to_uppercase()).flex_1().min_w_0())
                        .when(folded, |d| {
                            d.child(text(10.5, dim, projects.len().to_string()))
                        })
                        .on_click(self.proj_on(ProjAct::Fold(key), cx)),
                );
            }
            if folded {
                continue;
            }
            for p in projects {
                let id = p.id;
                let active = selected == Some(id);
                let state = d.state(id);
                let note = match p.kind {
                    Kind::Php => p
                        .php_version()
                        .map(|v| format!("PHP {}", envs::line(&v)))
                        .unwrap_or_default(),
                    kind => kind.name().to_owned(),
                };
                list = list.child(
                    div()
                        .id(SharedString::from(format!("proj-row-{id}")))
                        .h(px(36.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(12.))
                        .rounded(px(8.))
                        .cursor_pointer()
                        .when(active, |d| d.bg(g.picked))
                        .when(!active, |d| d.hover(|s| s.bg(g.hover)))
                        .tooltip(super::tree::tooltip(p.url(port)))
                        .child(state_dot(g, state, 9.))
                        .child(
                            line(13., if active { g.text } else { g.muted }, p.name.clone())
                                .flex_1()
                                .min_w_0(),
                        )
                        .when(p.favorite, |d| d.child(text(11., star_gold(), "★")))
                        .child(text(11., with_alpha_hsla(g.muted, 0.8), note))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.open_projects(Some(id), window, cx)
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.project_menu(id, false, ev.position, cx);
                            }),
                        ),
                );
            }
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(4.))
            .child(head)
            .child(list)
            .into_any_element()
    }

    /// The page: the folder, a new WordPress, the imports under way, the search, the cards, the
    /// settings of the one picked.
    pub(super) fn projects_view(
        &mut self,
        g: &Glass,
        page_w: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_proj_ui(window, cx);
        let selected = self.proj_selected();
        self.proj_fields_for(selected, window, cx);
        let t = self.config.settings.language.strings();
        let dir = self.projects_dir();
        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                text(24., g.text, t.cat_projects)
                    .font_weight(FontWeight::BOLD)
                    .flex_1()
                    .min_w_0(),
            )
            .when_some(dir.clone(), |d, _| {
                d.child(
                    chip(g, "proj-open-dir", &format!("📁  {}", t.projects_dir_open))
                        .on_click(self.proj_on(ProjAct::OpenDir, cx)),
                )
            })
            .child(
                chip(g, "proj-pick-dir", t.projects_dir_pick)
                    .on_click(self.proj_on(ProjAct::PickDir, cx)),
            )
            .child(
                chip(g, "proj-new-wp", &format!("+  {}", t.projects_wp_new))
                    .tooltip(super::tree::tooltip(t.projects_wp_hint))
                    .on_click(self.proj_on(ProjAct::NewWordPress, cx)),
            )
            .child(
                accent_button(g, "proj-import-btn", &format!("+  {}", t.projects_import))
                    .tooltip(super::tree::tooltip(t.projects_import_hint))
                    .on_click(self.proj_on(ProjAct::Import, cx)),
            );
        let mut body = div().flex_none().flex().flex_col().gap(px(10.)).child(header);
        if let Some(dir) = &dir {
            body = body.child(text(
                12.,
                g.muted,
                t.projects_dir_line
                    .replace("{path}", &dir.display().to_string()),
            ));
        }
        body = body.children(self.new_wordpress_form(g, cx));
        // What's being made or copied.
        let creating: Vec<String> = data(cx).creating.iter().map(|c| c.name.clone()).collect();
        for name in creating {
            body = body.child(text(
                12.,
                g.muted,
                format!("…  {}", t.projects_wp_creating.replace("{name}", &name)),
            ));
        }
        let importing: Vec<(String, Option<f32>, String)> = cx
            .global_mut::<Shared>()
            .projects
            .importing
            .iter_mut()
            .map(|job| {
                let fraction = job.copied.fraction();
                let left = fraction.map(|f| job.eta.said(f, t)).unwrap_or_default();
                (job.name.clone(), fraction, left)
            })
            .collect();
        for (name, fraction, left) in importing {
            let mut said = t.projects_importing.replace("{name}", &name);
            if let Some(f) = fraction {
                said += &format!("  ·  {:.0} %", f * 100.0);
            }
            if !left.is_empty() {
                said += &format!("  ·  {left}");
            }
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(text(12., g.muted, format!("…  {said}")))
                    .when_some(fraction, |d, f| d.child(bar(g, f, 320.))),
            );
        }
        if self.config.projects.is_empty() {
            body = body.child(
                div()
                    .pt(px(10.))
                    .child(text(13., g.muted, t.projects_empty)),
            );
        } else {
            body = body.child(self.projects_tools(g, cx));
            let groups = self.project_groups();
            if self.config.settings.projects_grouping == Grouping::Mine && groups.is_empty() {
                body = body.child(text(12., g.muted, t.projects_groups_hint));
            }
            // The cards, as many a row as fit, under their titles.
            let gap = if g.obsidian { blocks::GAP.0 } else { GAP };
            let width = (page_w - 48.0 - 12.0).max(CARD_W);
            let columns = ((width + gap) / (CARD_W + gap)).floor().max(1.0) as usize;
            let card_w = (width - gap * (columns as f32 - 1.0)) / columns as f32;
            if g.obsidian && self.blocks.step(selected, Instant::now()) {
                window.request_animation_frame();
            }
            let sections = self.projects_shown(true, cx);
            if sections.iter().all(|(_, l)| l.is_empty()) {
                let q = self
                    .proj_ui
                    .as_ref()
                    .map(|u| u.search.read(cx).text().trim().to_owned())
                    .unwrap_or_default();
                body = body.child(text(13., g.muted, t.projects_no_match.replace("{q}", &q)));
            }
            // A search shows what it finds, even under a folded title.
            let searching = self
                .proj_ui
                .as_ref()
                .is_some_and(|u| !u.search.read(cx).text().trim().is_empty());
            let grouping = self.config.settings.projects_grouping;
            for (title, list) in sections {
                if let Some(title) = title {
                    let key = fold_key(grouping, &title);
                    let folded =
                        !searching && self.config.settings.projects_folded.contains(&key);
                    body = body.child(
                        div()
                            .id(SharedString::from(format!("proj-section-{key}")))
                            .mt(px(4.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .cursor_pointer()
                            .child(icon(
                                if folded { "chevron-right" } else { "chevron-down" },
                                13.,
                                g.muted,
                            ))
                            .child(text(14.5, g.text, title).font_weight(FontWeight::BOLD))
                            .child(text(12., g.muted, list.len().to_string()))
                            .on_click(self.proj_on(ProjAct::Fold(key), cx)),
                    );
                    if folded {
                        continue;
                    }
                }
                if g.obsidian {
                    body = body.child(self.project_blocks(g, &list, columns, card_w, cx));
                    continue;
                }
                let mut grid = div().flex().flex_wrap().gap(px(GAP));
                for project in &list {
                    grid = grid.child(self.project_card(g, project, card_w, cx));
                }
                body = body.child(grid);
            }
            if let Some(id) = selected {
                body = body.child(self.project_settings(g, id, cx));
            }
            body = body.child(
                div()
                    .pt(px(8.))
                    .child(text(12.5, g.muted, t.projects_in_dir)),
            );
        }
        let scroll = self
            .proj_ui
            .as_ref()
            .map(|u| u.scroll.clone())
            .unwrap_or_default();
        div()
            .id("proj-page")
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .p(px(24.))
            // The blocks' eye goes with the pointer.
            .when(g.obsidian, |d| {
                d.on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, window, cx| {
                    let all = window.viewport_size();
                    this.blocks.lean.to =
                        (ev.position.x / all.width - 0.5, ev.position.y / all.height - 0.5);
                    cx.notify();
                }))
                .on_hover(cx.listener(|this, on: &bool, _, cx| {
                    if !on {
                        this.blocks.lean.to = (0., 0.);
                        this.blocks.hover = None;
                        cx.notify();
                    }
                }))
            })
            .child(body)
            .into_any_element()
    }

    /// The cards of the Obsidienne theme: the faces of blocks standing out of the page (see blocks.rs).
    fn project_blocks(
        &self,
        g: &Glass,
        list: &[Project],
        columns: usize,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let picked = self.proj_selected();
        let mut all = Vec::with_capacity(list.len());
        let mut faces = Vec::with_capacity(list.len());
        for (i, project) in list.iter().enumerate() {
            let out = self.blocks.out(project.id);
            let (x, y) = blocks::place(i, columns, width, out);
            let state = data(cx).state(project.id);
            all.push(blocks::Block {
                x,
                y,
                w: width,
                out,
                light: state_light(g, state),
                lit: state != State::Stopped || picked == Some(project.id),
            });
            let face = self.project_card(g, project, width, cx);
            faces.push(div().absolute().left(px(x)).top(px(y)).child(face));
        }
        let lean = self.blocks.lean.now;
        let page = self.proj_ui.as_ref().map(|u| u.scroll.clone());
        let behind = gpui::canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                let top = page.map_or(0., |p| f32::from(p.bounds().origin.y));
                blocks::paint(b, top, &all, lean, window);
            },
        );
        div()
            .relative()
            .w_full()
            .h(px(blocks::height(list.len(), columns)))
            .child(behind.absolute().top_0().left_0().size_full())
            .children(faces)
            .into_any_element()
    }

    /// Search, sort, grouping.
    fn projects_tools(&self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let Some(ui) = self.proj_ui.as_ref() else {
            return div().into_any_element();
        };
        let searching = !ui.search.read(cx).text().is_empty();
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .pt(px(6.))
            .child(div().w(px(240.)).child(field_box(g, ui.search.clone())))
            .when(searching, |d| {
                d.child(
                    super::dbpage::icon_button(g, "proj-search-clear", "x", t.close)
                        .on_click(self.proj_on(ProjAct::ClearSearch, cx)),
                )
            })
            .child(div().w(px(8.)))
            .child(text(12.5, g.muted, t.projects_sort))
            .child(
                pick(
                    g,
                    "proj-sort",
                    sort_name(self.config.settings.projects_sort, t).to_owned(),
                )
                .on_mouse_down(MouseButton::Left, self.proj_drop_on(Drop::Sort, cx)),
            )
            .child(text(12.5, g.muted, t.projects_grouping))
            .child(
                pick(
                    g,
                    "proj-grouping",
                    grouping_name(self.config.settings.projects_grouping, t).to_owned(),
                )
                .on_mouse_down(MouseButton::Left, self.proj_drop_on(Drop::Grouping, cx)),
            )
            .into_any_element()
    }

    /// The form of a new WordPress: its name, WordPress's version, its PHP and database server.
    fn new_wordpress_form(&self, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.config.settings.language.strings();
        let form = self.proj_ui.as_ref()?.new_wp.as_ref()?;
        let versions = form.versions.lock().unwrap().clone();
        let row = |label: &str, control: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .child(
                    div()
                        .w(px(150.))
                        .flex_none()
                        .child(text(13., g.muted, label.to_owned())),
                )
                .child(control)
        };
        let version = match &versions {
            None => text(12.5, g.muted, format!("…  {}", t.node_loading)).into_any_element(),
            Some(Err(e)) => text(12., colors::danger(), e.clone()).into_any_element(),
            Some(Ok(list)) => {
                let shown = form
                    .version
                    .as_ref()
                    .map(|v| {
                        if list.first() == Some(v) {
                            format!("{v}  ({})", t.projects_wp_latest)
                        } else {
                            v.clone()
                        }
                    })
                    .unwrap_or_default();
                pick(g, "wp-version", shown)
                    .on_mouse_down(MouseButton::Left, self.proj_drop_on(Drop::WpVersion, cx))
                    .into_any_element()
            }
        };
        let php = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                pick(
                    g,
                    "wp-php",
                    form.php
                        .clone()
                        .unwrap_or_else(|| t.projects_php_none.to_owned()),
                )
                .on_mouse_down(MouseButton::Left, self.proj_drop_on(Drop::WpPhp, cx)),
            )
            .child(
                link(g, "wp-php-more", t.projects_php_more)
                    .on_click(self.proj_on(ProjAct::EnvPage(DevTool::Php), cx)),
            );
        let db = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                pick(
                    g,
                    "wp-db",
                    form.db
                        .as_ref()
                        .map(|db| db.label(t.env_system))
                        .unwrap_or_else(|| t.projects_php_none.to_owned()),
                )
                .on_mouse_down(MouseButton::Left, self.proj_drop_on(Drop::WpDb, cx)),
            )
            .child(
                link(g, "wp-db-more", t.projects_db_more)
                    .on_click(self.proj_on(ProjAct::EnvPage(DevTool::Mysql), cx)),
            );
        let ok = projects::valid_site_name(form.name.read(cx).text())
            && form.version.is_some()
            && form.db.is_some();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .p(px(14.))
                .rounded(px(12.))
                .bg(with_alpha_hsla(g.hover, (g.hover.a * 0.6).max(0.03)))
                .border_1()
                .border_color(g.edge)
                .child(row(
                    t.projects_wp_name,
                    div()
                        .w(px(240.))
                        .child(field_box(g, form.name.clone()))
                        .into_any_element(),
                ))
                .child(row("WordPress", version))
                .child(row("PHP", php.into_any_element()))
                .child(row(t.projects_db_server, db.into_any_element()))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .pt(px(4.))
                        .child(
                            accent_button(g, "wp-create", t.projects_wp_create)
                                .when(!ok, |d| d.opacity(0.4))
                                .when(ok, |d| d.on_click(self.proj_on(ProjAct::WpCreate, cx))),
                        )
                        .child(
                            chip(g, "wp-cancel", t.cancel)
                                .on_click(self.proj_on(ProjAct::WpCancel, cx)),
                        ),
                )
                .into_any_element(),
        )
    }

    /// A project's card: its state and name, what it is, its address, its environment (PHP, nginx,
    /// its database); a click picks it, the one picked starts, opens or stops from it.
    fn project_card(
        &self,
        g: &Glass,
        project: &Project,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.config.settings.language.strings();
        let id = project.id;
        let picked = self.proj_selected() == Some(id);
        let d = data(cx);
        let state = d.state(id);
        let label = d.found.get(&id).and_then(|f| f.label.clone());
        let db_port = d.db_ports.get(&id).copied();
        let fresh = self.project_logs_new(project, cx);
        let nginx = self.installed(Env::Nginx, cx).first().cloned();
        let php = project.php_version();
        let db_missing = project.db.is_some() && project.db_server().is_none();
        let mut chips: Vec<(Env, String, bool, bool)> = vec![
            (
                Env::Php,
                php.map(|v| format!("PHP {v}"))
                    .unwrap_or_else(|| format!("PHP {}", t.projects_php_none)),
                project.php_version().is_none(),
                false,
            ),
            (
                Env::Nginx,
                nginx
                    .clone()
                    .map(|v| {
                        if v == envs::SYSTEM {
                            "nginx".to_owned()
                        } else {
                            format!("nginx {v}")
                        }
                    })
                    .unwrap_or_else(|| format!("nginx {}", t.projects_php_none)),
                nginx.is_none(),
                false,
            ),
        ];
        match &project.db {
            Some(db) => {
                let port = db_port
                    .filter(|p| *p != projects::DB_PORT)
                    .map(|p| format!(" :{p}"))
                    .unwrap_or_default();
                chips.push((
                    db.kind,
                    format!("{}{port}", db.label(t.env_system)),
                    db_missing,
                    false,
                ));
            }
            None => chips.push((Env::Mysql, t.projects_db_none.to_owned(), false, true)),
        }
        let chips = div()
            .flex_none()
            .flex()
            .gap(px(6.))
            .overflow_hidden()
            .children(chips.into_iter().map(|(kind, label, missing, none)| {
                let color = if missing {
                    colors::danger()
                } else if none {
                    with_alpha_hsla(g.muted, 0.6)
                } else {
                    env_color(kind)
                };
                div()
                    .h(px(22.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .px(px(8.))
                    .rounded_full()
                    .bg(with_alpha_hsla(color, 0.14))
                    .child(icon(env_icon(kind), 11., color))
                    .child(
                        text(
                            11.5,
                            if missing {
                                colors::danger()
                            } else if none {
                                g.muted
                            } else {
                                g.text
                            },
                            label,
                        )
                        .whitespace_nowrap(),
                    )
            }));
        let (state_text, state_color) = match state {
            State::Running => (t.projects_running, running_green()),
            State::Starting => (t.projects_starting, starting_amber()),
            State::Failed => (t.projects_failed, colors::danger()),
            State::Stopped => (t.projects_stopped, g.muted),
        };
        // What to do: on the card picked, start or open and stop; on the others, their state. Its
        // database, its cache and its logs from the right end, on all of them.
        let action: AnyElement = if picked {
            match state {
                State::Running => div()
                    .flex()
                    .gap(px(8.))
                    .flex_1()
                    .child(
                        big_button(
                            g,
                            ("proj-open", id.as_u128() as u64),
                            &format!("↗  {}", t.projects_open_site),
                            Some(running_green()),
                        )
                        .on_click(self.proj_on(ProjAct::Open(id), cx)),
                    )
                    .child(
                        big_button(
                            g,
                            ("proj-stop", id.as_u128() as u64),
                            &format!("■  {}", t.projects_stop),
                            None,
                        )
                        .on_click(self.proj_on(ProjAct::Stop(id), cx)),
                    )
                    .into_any_element(),
                State::Starting => text(
                    12.5,
                    starting_amber(),
                    format!("…  {}", t.projects_starting),
                )
                .flex_1()
                .into_any_element(),
                State::Stopped | State::Failed => div()
                    .flex()
                    .flex_1()
                    .child(
                        big_button(
                            g,
                            ("proj-launch", id.as_u128() as u64),
                            &format!("▶  {}", t.projects_launch),
                            Some(g.accent),
                        )
                        .on_click(self.proj_on(ProjAct::Open(id), cx)),
                    )
                    .into_any_element(),
            }
        } else {
            text(12., state_color, state_text)
                .flex_1()
                .into_any_element()
        };
        let key = id.as_u128() as u64;
        let mut buttons = div().flex().items_center().gap(px(6.)).flex_none();
        if project.db.is_some() {
            let name = d
                .found
                .get(&id)
                .and_then(|f| f.database.clone())
                .unwrap_or_else(|| project.name.clone());
            buttons = buttons.child(
                square(
                    g,
                    ("proj-db", key),
                    "database",
                    t.projects_open_db_tip.replace("{name}", &name),
                )
                .on_click(self.proj_on(ProjAct::Database(id), cx)),
            );
        }
        if projects::has_cache(project.kind) {
            buttons = buttons.child(
                square(
                    g,
                    ("proj-cache", key),
                    "sparkles",
                    t.projects_cache_tip.replace("{kind}", project.kind.name()),
                )
                .on_click(self.proj_on(ProjAct::Cache(id), cx)),
            );
        }
        buttons = buttons.child(
            div()
                .relative()
                .child(
                    square(
                        g,
                        ("proj-logs", key),
                        "file-text",
                        (if fresh {
                            t.projects_logs_new
                        } else {
                            t.projects_logs_tip
                        })
                        .to_owned(),
                    )
                    .on_click(self.proj_on(ProjAct::Logs(id), cx)),
                )
                .when(fresh, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(3.))
                            .right(px(3.))
                            .size(px(7.))
                            .rounded_full()
                            .bg(colors::danger()),
                    )
                }),
        );
        let star_color = if project.favorite {
            star_gold()
        } else {
            with_alpha_hsla(g.muted, 0.7)
        };
        let group = (!project.group.is_empty()
            && self.config.settings.projects_grouping != Grouping::Mine)
            .then(|| project.group.clone());
        let accent = g.accent;
        div()
            .id(SharedString::from(format!("proj-card-{id}")))
            .group(SharedString::from(format!("proj-card-{id}")))
            .w(px(width))
            .h(px(if g.obsidian { blocks::HEIGHT } else { 146. }))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(14.))
            .cursor_pointer()
            .map(|d| {
                if g.obsidian {
                    let light = state_light(g, state);
                    return stone(d, light, state != State::Stopped, self.blocks.out(id)).on_hover(
                        cx.listener(move |this, on: &bool, _, cx| {
                            if *on {
                                this.blocks.hover = Some(id);
                            } else if this.blocks.hover == Some(id) {
                                this.blocks.hover = None;
                            }
                            cx.notify();
                        }),
                    );
                }
                d.rounded(px(12.))
                    .bg(with_alpha_hsla(g.hover, (g.hover.a * 0.6).max(0.03)))
                    .border_1()
                    .border_color(if picked { accent } else { g.edge })
                    .when(picked, |d| d.border_2())
                    .when(!picked, |d| d.hover(|s| s.bg(g.hover)))
            })
            .on_click(self.proj_on(ProjAct::Select(id), cx))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.project_menu(id, true, ev.position, cx);
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(if g.obsidian && state != State::Stopped {
                        obsidian::dot(9., state_light(g, state), true)
                    } else {
                        state_dot(g, state, 9.)
                    })
                    .child(
                        line(15., g.text, project.name.clone())
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(g.obsidian, |d| {
                                d.font_family(obsidian::WIDE).font_weight(FontWeight::NORMAL)
                            })
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        text(
                            11.,
                            g.muted,
                            label.unwrap_or_else(|| project.kind.name().to_owned()),
                        )
                        .whitespace_nowrap(),
                    )
                    .child(
                        div()
                            .id(("proj-star", key))
                            .size(px(20.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .text_size(px(13.))
                            .text_color(star_color)
                            .hover(|s| s.bg(g.hover))
                            .tooltip(super::tree::tooltip(if project.favorite {
                                t.projects_unfavorite
                            } else {
                                t.projects_favorite_tip
                            }))
                            .when(!project.favorite, |d| {
                                d.invisible().group_hover(
                                    SharedString::from(format!("proj-card-{id}")),
                                    |s| s.visible(),
                                )
                            })
                            .child(if project.favorite { "★" } else { "☆" })
                            .on_click(self.proj_on(ProjAct::Favorite(id, !project.favorite), cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        line(
                            11.5,
                            with_alpha_hsla(accent, 0.9),
                            project.url(self.config.settings.projects_port),
                        )
                        .flex_1()
                        .min_w_0(),
                    )
                    .when_some(group, |d, gname| {
                        d.child(text(11., with_alpha_hsla(g.muted, 0.85), gname))
                    }),
            )
            .child(chips)
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(28.))
                    .child(action)
                    .child(buttons),
            )
            .into_any_element()
    }

    /// Where project `id` stands with Xdebug: None when unavailable; Some(Err(what it says)) while
    /// downloading; Some(Ok(on)).
    fn project_xdebug_state(&self, id: Uuid, cx: &mut gpui::App) -> Option<Result<bool, String>> {
        let t = self.config.settings.language.strings();
        if let Some(job) = cx
            .global_mut::<Shared>()
            .projects
            .xdebug
            .as_mut()
            .filter(|j| j.id == id)
        {
            let p = *job.progress.lock().unwrap();
            let mut said = t.projects_xdebug_downloading.to_owned();
            if p.total > 0 && p.received < p.total {
                let fraction = p.received as f32 / p.total as f32;
                said += &format!("  ·  {:.0} %", fraction * 100.0);
                let left = job.eta.said(fraction, t);
                if !left.is_empty() {
                    said += &format!("  ·  {left}");
                }
            }
            return Some(Err(said));
        }
        let project = self.project(id)?;
        let php = project.php_version()?;
        envs::xdebug_path(&php)?;
        // Ticked only when there: else (another PHP version, PHP reinstalled) it runs without, and
        // ticking it again downloads it.
        Some(Ok(project.xdebug && envs::has_xdebug(&php)))
    }

    /// The settings of the project picked: a change while it runs restarts it.
    fn project_settings(&self, g: &Glass, id: Uuid, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let Some(project) = self.project(id).cloned() else {
            return div().into_any_element();
        };
        let Some(ui) = self.proj_ui.as_ref() else {
            return div().into_any_element();
        };
        let found = self.project_database(&project, cx);
        let xdebug = self.project_xdebug_state(id, cx);
        let error = data(cx).errors.get(&id).cloned();
        let row = |label: &str, control: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(18.))
                .min_h(px(30.))
                .child(
                    div()
                        .w(px(170.))
                        .flex_none()
                        .child(text(13., g.muted, label.to_owned())),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(control),
                )
        };
        let boxed = |f: Option<Entity<Field>>, w: f32| {
            div()
                .w(px(w))
                .children(f.map(|f| field_box(g, f)))
                .into_any_element()
        };
        let php = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                pick(
                    g,
                    "proj-php",
                    project
                        .php_version()
                        .unwrap_or_else(|| t.projects_php_none.to_owned()),
                )
                .on_mouse_down(MouseButton::Left, self.proj_drop_on(Drop::Php(id), cx)),
            )
            .child(
                link(g, "proj-php-more", t.projects_php_more)
                    .on_click(self.proj_on(ProjAct::EnvPage(DevTool::Php), cx)),
            );
        let db = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                pick(
                    g,
                    "proj-db-pick",
                    project
                        .db
                        .as_ref()
                        .map(|db| db.label(t.env_system))
                        .unwrap_or_else(|| t.projects_db_none.to_owned()),
                )
                .on_mouse_down(MouseButton::Left, self.proj_drop_on(Drop::Db(id), cx)),
            )
            .child(
                link(g, "proj-db-more", t.projects_db_more)
                    .on_click(self.proj_on(ProjAct::EnvPage(DevTool::Mysql), cx)),
            )
            .child(
                link(g, "proj-import-sql", t.projects_import_sql)
                    .tooltip(super::tree::tooltip(t.sql_body))
                    .on_click(self.proj_on(ProjAct::ImportSql(id), cx)),
            );
        let group = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(boxed(ui.group.clone(), 180.))
            .child(
                super::dbpage::drop_chip(g, "proj-group-pick")
                    .on_mouse_down(MouseButton::Left, self.proj_drop_on(Drop::Group(id), cx)),
            )
            .child(div().w(px(8.)))
            .child(
                div()
                    .id("proj-fav")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .child(super::dbpage::checkbox(g, project.favorite, false))
                    .child(text(13., g.text, t.projects_favorite_label))
                    .on_click(self.proj_on(ProjAct::Favorite(id, !project.favorite), cx)),
            );
        let xdebug = match xdebug {
            Some(Err(said)) => text(12.5, g.muted, format!("…  {said}")).into_any_element(),
            None => text(12.5, g.muted, t.projects_xdebug_unavailable).into_any_element(),
            Some(Ok(on)) => div()
                .id("proj-xdebug")
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .tooltip(super::tree::tooltip(t.projects_xdebug_tip))
                .child(super::dbpage::checkbox(g, on, false))
                .child(text(13., g.text, t.projects_xdebug_check))
                .on_click(self.proj_on(ProjAct::Xdebug(id, !on), cx))
                .into_any_element(),
        };
        let panel = if g.obsidian {
            obsidian::slab(g).relative()
        } else {
            div()
                .bg(with_alpha_hsla(g.hover, (g.hover.a * 0.6).max(0.03)))
                .border_1()
                .border_color(g.edge)
        };
        let mut card = panel
            .max_w(px(760.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(16.))
            .rounded(px(12.))
            .child(row(t.projects_name, boxed(ui.name.clone(), 260.)))
            .child(row(
                t.projects_kind,
                pick(g, "proj-kind", project.kind.name().to_owned())
                    .on_mouse_down(MouseButton::Left, self.proj_drop_on(Drop::Kind(id), cx))
                    .into_any_element(),
            ))
            .child(row("PHP", php.into_any_element()))
            .child(row(t.projects_db_server, db.into_any_element()))
            .child(row(t.projects_group, group.into_any_element()));
        if let Some(db) = found {
            card = card.child(row(
                t.projects_database,
                text(12., g.text, db)
                    .font_family(crate::ui::pane::mono_font())
                    .into_any_element(),
            ));
        }
        card = card
            .child(row(t.projects_root, boxed(ui.root.clone(), 260.)))
            .child(row(
                t.projects_path,
                text(12., g.text, project.path.display().to_string())
                    .font_family(crate::ui::pane::mono_font())
                    .into_any_element(),
            ))
            .child(row(
                t.projects_logs,
                link(g, "proj-logs-show", t.projects_logs_show)
                    .on_click(self.proj_on(ProjAct::Logs(id), cx))
                    .into_any_element(),
            ))
            .child(row("Xdebug", xdebug));
        div()
            .pt(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(text(17., g.text, t.projects_settings).font_weight(FontWeight::SEMIBOLD))
                    .child(
                        chip(g, "proj-terminal", t.projects_terminal)
                            .on_click(self.proj_on(ProjAct::Terminal(id), cx)),
                    )
                    .child(
                        chip(g, "proj-folder", t.projects_folder)
                            .on_click(self.proj_on(ProjAct::Folder(id), cx)),
                    ),
            )
            .when_some(error, |d, e| d.child(text(12.5, colors::danger(), e)))
            .child(card)
            .into_any_element()
    }

    /// The windows of the projects: their logs, the naming of a new group.
    pub(super) fn projects_layer(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let g = cx.global::<crate::ui::Look>().glass;
        let t = self.config.settings.language.strings();
        let ui = self.proj_ui.as_ref()?;
        if let Some((_, field)) = &ui.new_group {
            let body = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(field_box(&g, field.clone()))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            accent_button(&g, "group-create", t.projects_group_create)
                                .on_click(self.proj_on(ProjAct::GroupCreate, cx)),
                        )
                        .child(
                            chip(&g, "group-cancel", t.cancel)
                                .on_click(self.proj_on(ProjAct::GroupCancel, cx)),
                        ),
                );
            return Some(modal(
                &g,
                "proj-group",
                t.projects_group_new_title.to_owned(),
                360.,
                body.into_any_element(),
                ProjAct::GroupCancel,
                cx,
            ));
        }
        if ui.logs.is_some() {
            return self.logs_window(&g, cx);
        }
        None
    }

    /// The window of a project's logs: the errors of its site (nginx), those of its PHP version and
    /// its requests, the end read again every second, the errors in red.
    fn logs_window(&mut self, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.config.settings.language.strings();
        let (id, which) = self
            .proj_ui
            .as_ref()?
            .logs
            .as_ref()
            .map(|v| (v.id, v.which))?;
        let Some(project) = self.project(id).cloned() else {
            if let Some(ui) = self.proj_ui.as_mut() {
                ui.logs = None;
            }
            return None;
        };
        let path = log_path(&project, which);
        let view = self.proj_ui.as_mut()?.logs.as_mut()?;
        if view.read.is_none_or(|at| at.elapsed() >= READ_EVERY) {
            let text = path.as_deref().map(tail).unwrap_or_default();
            if text != view.text {
                view.text = text;
                view.scroll.scroll_to_bottom();
            }
            view.read = Some(Instant::now());
        }
        let (text_all, scroll) = (view.text.clone(), view.scroll.clone());
        // Shown: what came so far is seen.
        cx.global_mut::<Shared>()
            .projects
            .logs_seen
            .insert(id, SystemTime::now());
        let php = project
            .php_version()
            .map(|v| t.projects_logs_php.replace("{version}", &v));
        let tabs: Vec<(Which, String)> = [
            (Which::Site, Some(t.projects_logs_site.to_owned())),
            (Which::Php, php),
            (Which::Requests, Some(t.projects_logs_requests.to_owned())),
        ]
        .into_iter()
        .filter_map(|(w, l)| Some((w, l?)))
        .collect();
        let tabs = div()
            .flex()
            .gap(px(6.))
            .children(tabs.into_iter().map(|(w, label)| {
                super::dbpage::toggle_chip(
                    g,
                    SharedString::from(format!("logs-{w:?}")),
                    &label,
                    w == which,
                )
                .on_click(self.proj_on(ProjAct::LogsShow(w), cx))
            }));
        let lines: Vec<&str> = text_all.lines().collect();
        // The last lines only: a long log stays quick to draw.
        let shown = &lines[lines.len().saturating_sub(1500)..];
        let content = div()
            .id("logs-text")
            .h(px(420.))
            .overflow_scroll()
            .track_scroll(&scroll)
            .p(px(10.))
            .rounded(px(8.))
            .bg(with_alpha_hsla(g.base, 0.6))
            .font_family(crate::ui::pane::mono_font())
            .text_size(px(11.5))
            .when(text_all.trim().is_empty(), |d| {
                d.child(text(12.5, g.muted, t.projects_logs_empty).font_family(crate::ui::ui_font()))
            })
            .children(shown.iter().map(|l| {
                div()
                    .whitespace_nowrap()
                    .text_color(if is_error(l) {
                        colors::danger()
                    } else {
                        g.text
                    })
                    .child(if l.is_empty() {
                        " ".to_owned()
                    } else {
                        (*l).to_owned()
                    })
            }));
        let body = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(tabs)
            .when(which == Which::Php, |d| {
                d.child(text(11.5, g.muted, t.projects_logs_php_shared))
            })
            .child(content)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        chip(g, "logs-clear", &format!("🗑  {}", t.projects_logs_clear))
                            .on_click(self.proj_on(ProjAct::LogsClear, cx)),
                    )
                    .child(
                        chip(g, "logs-folder", &format!("📁  {}", t.projects_open_logs))
                            .on_click(self.proj_on(ProjAct::LogsFolder, cx)),
                    )
                    .when_some(path, |d, p| {
                        d.child(line(11., g.muted, p.display().to_string()).min_w_0())
                    }),
            );
        Some(modal(
            g,
            "proj-logs",
            t.projects_logs_title.replace("{name}", &project.name),
            920.,
            body.into_any_element(),
            ProjAct::LogsClose,
            cx,
        ))
    }
}

/// A bar `fraction` filled.
pub(super) fn bar(g: &Glass, fraction: f32, w: f32) -> gpui::Div {
    div()
        .w(px(w))
        .h(px(5.))
        .rounded(px(3.))
        .bg(g.hover)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .bg(g.accent)
                .w(gpui::relative(fraction.clamp(0.0, 1.0))),
        )
}

/// A wide button of a card: filled when `fill`.
fn big_button(
    g: &Glass,
    id: impl Into<gpui::ElementId>,
    label: &str,
    fill: Option<Hsla>,
) -> gpui::Stateful<gpui::Div> {
    let b = div()
        .id(id)
        .flex_1()
        .h(px(28.))
        .rounded(px(7.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_size(px(13.))
        .whitespace_nowrap()
        .child(label.to_owned());
    match fill {
        Some(fill) if g.obsidian => obsidian::thick(b, fill)
            .text_color(g.on_accent)
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|s| s.opacity(0.9)),
        None if g.obsidian => obsidian::raise(b.relative(), g.accent).hover(|s| s.opacity(0.85)),
        Some(fill) => b
            .bg(fill)
            .text_color(gpui::white())
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|s| s.opacity(0.9)),
        None => b
            .bg(g.hover)
            .border_1()
            .border_color(g.edge)
            .hover(|s| s.bg(g.picked)),
    }
}

/// A window over the page: a veil, a panel with its title and ✕, `body`; a click on the veil or ✕
/// does `close`.
pub(super) fn modal(
    g: &Glass,
    id: &'static str,
    title: String,
    width: f32,
    body: AnyElement,
    close: ProjAct,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let (c1, c2) = (close.clone(), close);
    div()
        .id(id)
        .occlude()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .bg(gpui::hsla(0., 0., 0., 0.4))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| this.proj_act(c1.clone(), window, cx)),
        )
        .child(
            glass_panel(g)
                .id(SharedString::from(format!("{id}-box")))
                .w(px(width))
                .max_w(gpui::relative(0.94))
                .max_h(gpui::relative(0.92))
                .p(px(22.))
                .rounded(px(20.))
                .bg(with_alpha_hsla(g.panel, 0.97))
                .flex()
                .flex_col()
                .gap(px(12.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(17.))
                                .font_weight(FontWeight::BOLD)
                                .child(title),
                        )
                        .child(
                            super::dbpage::icon_button(
                                g,
                                SharedString::from(format!("{id}-x")),
                                "x",
                                "",
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, window, cx| {
                                    this.proj_act(c2.clone(), window, cx)
                                },
                            )),
                        ),
                )
                .child(body),
        )
        .into_any_element()
}

/// What Claude asks of the PHP projects (`ronnie projects`, `ronnie project …`): answered in words.
impl Shell {
    /// A project by its name or its address's name, whatever the case.
    fn project_named(&self, name: &str) -> Result<Uuid, String> {
        let wanted = name.trim().to_lowercase();
        self.config
            .projects
            .iter()
            .find(|p| p.name.to_lowercase() == wanted || p.slug() == wanted)
            .map(|p| p.id)
            .ok_or_else(|| format!("no PHP project {name} (see `ronnie projects`)"))
    }

    pub(super) fn projects_text(&self, cx: &gpui::App) -> String {
        let port = self.config.settings.projects_port;
        let d = data(cx);
        let mut out = match self.projects_dir() {
            Some(dir) => format!(
                "The folder of the projects: {} (each folder in it is a project; one copied in shows up)\n",
                dir.display()
            ),
            None => String::new(),
        };
        if self.config.projects.is_empty() {
            out.push_str("No PHP project yet.\n");
        }
        for p in &self.config.projects {
            let state = match d.state(p.id) {
                State::Stopped => "stopped".to_owned(),
                State::Starting => "starting".to_owned(),
                State::Running => "running".to_owned(),
                State::Failed => format!(
                    "didn't start: {}",
                    d.errors.get(&p.id).map(String::as_str).unwrap_or("?")
                ),
            };
            let label = d
                .found
                .get(&p.id)
                .and_then(|f| f.label.clone())
                .unwrap_or_else(|| p.kind.name().to_owned());
            let php = match (&p.php, p.php_version()) {
                (_, Some(v)) => format!("PHP {v}"),
                (Some(v), None) => format!("PHP {v} (not installed)"),
                (None, None) => "no PHP installed".to_owned(),
            };
            let db = p.db.as_ref().map_or_else(
                || "no database".to_owned(),
                |db| {
                    format!(
                        "{}{}",
                        db.label("system"),
                        if p.db_server().is_none() {
                            " (not installed)"
                        } else {
                            ""
                        }
                    )
                },
            );
            let root = if p.root.is_empty() {
                String::new()
            } else {
                format!(", root {}", p.root)
            };
            out.push_str(&format!(
                "- \"{}\" ({label}) {state}, {}: {}, {php}, {db}{root}\n",
                p.name,
                p.url(port),
                p.path.display()
            ));
        }
        let installed: Vec<String> = Env::ALL
            .iter()
            .map(|k| {
                let list = envs::installed(*k);
                format!(
                    "{} {}",
                    k.name(),
                    if list.is_empty() {
                        "none".to_owned()
                    } else {
                        list.join(", ")
                    }
                )
            })
            .collect();
        out.push_str(&format!("Installed in Ronnie: {}", installed.join("; ")));
        out
    }

    /// A project's settings as Claude gives them, checked (what they name installed).
    fn project_apply(
        project: &mut Project,
        settings: &crate::drive::ProjectSettings,
    ) -> Result<(), String> {
        if let Some(kind) = &settings.kind {
            project.kind = match kind.to_lowercase().as_str() {
                "php" => Kind::Php,
                "wordpress" => Kind::WordPress,
                "prestashop" => Kind::PrestaShop,
                "laravel" => Kind::Laravel,
                _ => return Err(format!("{kind}: php, laravel, wordpress or prestashop")),
            };
            if settings.root.is_none() && project.kind == Kind::Laravel {
                project.root = "public".into();
            }
        }
        if let Some(root) = &settings.root {
            let root = root.trim().trim_matches('/').to_owned();
            if root.split('/').any(|part| part == "..") {
                return Err(format!("{root}: a folder in the project's"));
            }
            project.root = root;
        }
        if let Some(php) = &settings.php {
            let installed = envs::installed(Env::Php);
            let version = installed
                .iter()
                .find(|v| *v == php)
                .or_else(|| installed.iter().find(|v| v.starts_with(&format!("{php}."))))
                .cloned();
            project.php = Some(version.ok_or_else(|| format!("PHP {php} isn't installed in Ronnie (installed: {}); `ronnie env install php {php}` once the user agrees", if installed.is_empty() { "none".into() } else { installed.join(", ") }))?);
        }
        if let Some(db) = &settings.db {
            project.db = match db.to_lowercase().as_str() {
                "none" | "" => None,
                spec => {
                    let (kind, version) = spec
                        .split_once(':')
                        .map_or((spec, None), |(k, v)| (k, Some(v)));
                    let kind = match kind {
                        "mysql" => Env::Mysql,
                        "mariadb" => Env::Mariadb,
                        _ => return Err(format!("{db}: none, mysql, mariadb, or mysql:<version>")),
                    };
                    let installed = envs::installed(kind);
                    let found = match version {
                        Some(v) => installed
                            .iter()
                            .find(|i| *i == v || i.starts_with(&format!("{v}.")))
                            .cloned(),
                        None => installed.first().cloned(),
                    };
                    let version = found.ok_or_else(|| format!("{} {} isn't installed in Ronnie; `ronnie env install {} <version>` once the user agrees", kind.name(), version.unwrap_or(""), kind.name().to_lowercase()))?;
                    Some(Db { kind, version })
                }
            };
        }
        Ok(())
    }

    pub(super) fn project_new_asked(
        &mut self,
        name: &str,
        settings: &crate::drive::ProjectSettings,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let name = name.trim();
        if self.read_only(cx) {
            return Err("this Ronnie is read-only (another one runs)".into());
        }
        if !projects::valid_site_name(name) {
            return Err(format!(
                "{name}: not a project's name (no / \\ : * ? \" < > |, not wamp…)"
            ));
        }
        if let Ok(id) = self.project_named(name) {
            let path = self
                .project(id)
                .map(|p| p.path.display().to_string())
                .unwrap_or_default();
            return Err(format!(
                "the PHP project {name} exists already ({path}): `ronnie project set` changes it"
            ));
        }
        let dir = self.projects_dir().ok_or("no folder for the projects")?;
        let folder = dir.join(name);
        if folder.exists() {
            return Err(format!("{} exists already", folder.display()));
        }
        let mut project = Project::of_folder(&folder);
        if project.php.is_none() {
            project.php = envs::installed(Env::Php).into_iter().next();
        }
        Self::project_apply(&mut project, settings)?;
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let url = project.url(self.config.settings.projects_port);
        let id = project.id;
        self.config.projects.push(project);
        self.config.projects.sort_by_key(|p| p.name.to_lowercase());
        let t = self.config.settings.language.strings();
        self.claude_notice(t.claude_made_project, name.to_owned(), Lead::Project(id));
        let missing = self.project_missing(id);
        cx.notify();
        Ok(format!(
            "PHP project {name} made: its folder {} (empty: put the site in it), its address {url} once started (`ronnie project start {name}`).{missing}",
            folder.display()
        ))
    }

    pub(super) fn project_set_asked(
        &mut self,
        name: &str,
        settings: &crate::drive::ProjectSettings,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let id = self.project_named(name)?;
        let k = self
            .config
            .projects
            .iter()
            .position(|p| p.id == id)
            .ok_or("gone")?;
        let mut project = self.config.projects[k].clone();
        Self::project_apply(&mut project, settings)?;
        self.config.projects[k] = project;
        cx.global_mut::<Shared>().projects.found.remove(&id);
        let restarted = if data(cx).running.contains(&id) {
            let (d, waker) = data_mut(cx);
            d.restart(id, &waker);
            " It restarts with them."
        } else {
            ""
        };
        cx.notify();
        Ok(format!(
            "{name} changed.{restarted}{}",
            self.project_missing(id)
        ))
    }

    pub(super) fn project_start_asked(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let id = self.project_named(name)?;
        let url = self
            .project(id)
            .map(|p| p.url(self.config.settings.projects_port))
            .unwrap_or_default();
        if data(cx).running.contains(&id) {
            return Ok(format!("{name} runs already: {url}"));
        }
        let missing = self.project_missing(id);
        if !missing.is_empty() {
            return Err(format!("{name} can't start yet.{missing}"));
        }
        self.project_start(id, false, window, cx);
        Ok(format!(
            "Starting {name}: {url} once it runs (`ronnie projects` says when, or why not)."
        ))
    }

    pub(super) fn project_stop_asked(
        &mut self,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let id = self.project_named(name)?;
        if !data(cx).running.contains(&id) {
            return Ok(format!("{name} isn't running."));
        }
        let (d, waker) = data_mut(cx);
        d.stop(id, &waker);
        Ok(format!("Stopping {name}."))
    }

    /// What a project still needs installed to start, in words ("" when nothing).
    fn project_missing(&self, id: Uuid) -> String {
        let Some(project) = self.project(id) else {
            return String::new();
        };
        let mut missing = Vec::new();
        if project.php_version().is_none() {
            missing.push("PHP (`ronnie env available php`)".to_owned());
        }
        if envs::installed(Env::Nginx).is_empty() {
            missing.push(match envs::system_only(Env::Nginx) {
                Some(how) => format!("nginx, on the system: `{how}`"),
                None => "nginx (`ronnie env available nginx`)".to_owned(),
            });
        }
        if let (Some(db), None) = (&project.db, project.db_server()) {
            missing.push(format!(
                "{} (`ronnie env available {}`)",
                db.label("system"),
                db.kind.name().to_lowercase()
            ));
        }
        if missing.is_empty() {
            String::new()
        } else {
            format!(
                " Missing: {}; to install once the user agrees.",
                missing.join(", ")
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_errors_are_told_from_the_rest() {
        assert!(is_error(
            "2026/11/05 10:00:00 [error] 1234#0: *1 FastCGI sent in stderr: \"PHP message: ...\""
        ));
        assert!(is_error(
            "[05-Nov-2026 10:00:00 Europe/Paris] PHP Fatal error:  Uncaught Error: Call to undefined function"
        ));
        assert!(is_error(
            "PHP Warning:  Undefined variable $x in /site/index.php on line 3"
        ));
        assert!(!is_error(
            "[05-Nov-2026 10:00:00 Europe/Paris] PHP Deprecated:  strftime() is deprecated"
        ));
        assert!(!is_error(
            "127.0.0.1 - - [05/Nov/2026:10:00:00 +0100] \"GET / HTTP/1.1\" 200 512"
        ));
    }

    #[test]
    fn the_end_of_a_long_log_starts_at_a_line() {
        let path =
            std::env::temp_dir().join(format!("ronnie-gpui-tail-{}.log", std::process::id()));
        let line = "a line of the log, long enough to fill it quickly\n";
        let text = line.repeat((TAIL_BYTES as usize / line.len()) + 100);
        std::fs::write(&path, &text).unwrap();
        let end = tail(&path);
        assert!(end.len() as u64 <= TAIL_BYTES);
        assert!(end.starts_with("a line"));
        assert!(end.lines().all(|l| l == line.trim_end()));
        let _ = std::fs::remove_file(&path);
        assert_eq!(tail(&path), "");
    }
}
