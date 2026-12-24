//! The window in the « Verre » look: the wallpaper, the island on the left (the tabs as cards), the
//! header (where the tab is, the search, the machine's state), the panes of the tab shown, split as
//! saved, and the dock in the header.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, BoxShadow, ClickEvent, Context, CursorStyle, Entity, FocusHandle, FontWeight, Hsla, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent, SharedString, Window, WindowBackgroundAppearance, div, point,
    prelude::*, px, relative,
};
use uuid::Uuid;

mod backup;
mod blocks;
mod assistant;
pub(super) mod claudelist;
mod closing;
pub(super) mod christmas;
mod docs;
mod drive;
mod live;
mod stranger;
mod forge;
mod health;
mod gitview;
mod editors;
mod dbconn;
mod dbdialogs;
mod dbgrid;
mod dbobjects;
mod dbpage;
mod dbsql;
mod fileviews;
mod island;
mod islanddrag;
mod items;
mod notices;
mod musicstats;
pub(super) mod notifpage;
mod notespage;
mod overlays;
mod palette;
mod obsidian;
mod overture;
mod pile;
mod rack;
mod slabs;
mod sleeve;
mod paths;
mod sudopass;
mod sshshare;
mod serverspage;
pub(super) mod recap;
mod panebar;
mod settings;
mod sftpview;
mod dictation;
mod keepactive;
mod tabwindow;
mod splash;
mod lights;
mod tour;
mod sshclaude;
mod sshprompt;
mod upload;
pub(super) mod devdata;
mod devpage;
mod mailpage;
mod diskpage;
mod procspage;
pub(super) mod projdata;
mod projimports;
mod projpage;
pub(super) mod musicdata;
mod musicpage;
mod trackchat;
pub(super) mod trackdata;
mod trackforms;
mod trackpage;
mod tree;
mod updates;

use super::colors::{self, Glass, hex, stone};
use super::pane::TermPane;
use super::{Look, Shared, keys, new_pane_id};
use closing::Closing;
use crate::config::{self, Config, Layout, SessionTab, TabState};
use crate::pane::{Axis, Direction, Node, PaneId};
use crate::terminal::Terminal;
use crate::waker::Waker;

/// Space around and between the panes of glass.
const GAP: f32 = 14.0;

/// A page shown in place of the tabs (the dock's buttons).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Page {
    Notes,
    Track,
    Music,
    Dev,
    Procs,
    /// What takes the room on the disks (see shell/diskpage.rs).
    Disk,
    Projects,
    /// The notifications' history (from the bell).
    Notifs,
    /// The SSH section's home: every server's state (see shell/serverspage.rs).
    Servers,
}
/// How narrow and how wide the island may be dragged.
const ISLAND_MIN: f32 = 240.0;
const ISLAND_MAX: f32 = 560.0;
const HEADER_H: f32 = 64.0;
/// How long a local shell may stay silent at its start before it is started again (Windows).
const SHELL_STALL: Duration = Duration::from_secs(10);
const PANE_HEAD: f32 = 38.0;
/// The least a pane is given in height: its bar, whole, and its border.
const PANE_MIN_H: f32 = PANE_HEAD + 4.0;
/// Lines of a terminal kept to show again next time.
const SCROLLBACK_SAVED: usize = 5000;

/// A tab: its panes split as saved, and what each pane keeps across restarts.
struct Tab {
    name: Option<String>,
    color: Option<ecolor::Color32>,
    layout: Node,
    panes: HashMap<PaneId, Entity<TermPane>>,
    focused: PaneId,
    /// One pane alone over the whole tab, with how many panes the tab had then.
    zoomed: Option<(PaneId, usize)>,
    profile: Option<Uuid>,
    ssh: Option<Uuid>,
    db: Option<Uuid>,
    cwds: HashMap<PaneId, PathBuf>,
    histories: HashMap<PaneId, Uuid>,
    names: HashMap<PaneId, String>,
    startup: HashMap<PaneId, String>,
    startup_due: HashMap<PaneId, Instant>,
    /// Panes whose shell was started again for staying silent (Windows): once only.
    stall_restarted: std::collections::HashSet<PaneId>,
    nodes: HashMap<PaneId, String>,
    /// Panes whose shell starts the first time the tab is shown.
    pending: Vec<PaneId>,
    root: Option<PathBuf>,
    /// Files opened beside the terminals, and the one shown in their place.
    docs: Vec<docs::Doc>,
    doc: Option<usize>,
    /// Its git side (the island's « Git »), and whether the file it compares shows in place of the
    /// terminals.
    git: Option<gitview::GitSide>,
    show_diff: bool,
    /// An SSH tab's file manager (FileZilla style), and whether it shows in place of the terminal.
    files: Option<sftpview::FilesView>,
    show_files: bool,
    /// A database tab's view (tables, content, SQL...), shown in place of the terminal.
    db_page: Option<dbpage::DbPage>,
    /// A command done while the tab wasn't in sight: whether it went well, what it was.
    done: Option<(bool, String)>,
    /// When it was last shown: the island's Local / SSH / BDD bring back the last one of theirs.
    seen: Option<Instant>,
}

impl Tab {
    fn new(layout: Node) -> Self {
        let focused = layout.first_leaf();
        Self {
            name: None,
            color: None,
            layout,
            panes: HashMap::new(),
            focused,
            zoomed: None,
            profile: None,
            ssh: None,
            db: None,
            cwds: HashMap::new(),
            histories: HashMap::new(),
            names: HashMap::new(),
            startup: HashMap::new(),
            startup_due: HashMap::new(),
            stall_restarted: Default::default(),
            nodes: HashMap::new(),
            pending: Vec::new(),
            root: None,
            docs: Vec::new(),
            doc: None,
            git: None,
            show_diff: false,
            files: None,
            show_files: false,
            db_page: None,
            done: None,
            seen: None,
        }
    }

    fn layout_of(&self, node: &Node) -> Layout {
        match node {
            Node::Leaf(id) => Layout::Pane {
                cwd: self.cwds.get(id).cloned(),
                history: self.histories.get(id).copied(),
                name: self.names.get(id).cloned(),
                startup: self.startup.get(id).cloned(),
                node: self.nodes.get(id).cloned(),
            },
            Node::Split { axis, ratio, a, b } => Layout::Split { axis: *axis, ratio: *ratio, a: Box::new(self.layout_of(a)), b: Box::new(self.layout_of(b)) },
        }
    }

    fn state(&mut self, cx: &gpui::App) -> TabState {
        for (id, pane) in &self.panes {
            if let Some(cwd) = pane.read(cx).term.cwd() {
                self.cwds.insert(*id, cwd);
            }
        }
        let focused = self.layout.leaves().iter().position(|id| *id == self.focused).unwrap_or(0);
        TabState { name: self.name.clone(), color: self.color, layout: self.layout_of(&self.layout), focused, root: self.root.clone() }
    }

    fn title(&self, cx: &gpui::App) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        self.panes.get(&self.focused).and_then(|p| p.read(cx).term.title().map(str::to_owned)).unwrap_or_else(|| "Terminal".to_owned())
    }

    fn zoomed_pane(&mut self) -> Option<PaneId> {
        let count = self.layout.leaves().len();
        if self.zoomed.is_some_and(|(z, n)| n != count || z != self.focused || !self.panes.contains_key(&z)) {
            self.zoomed = None;
        }
        self.zoomed.map(|(z, _)| z)
    }
}

/// A divider being dragged: the split it belongs to (known by its second half's first pane), its
/// direction, and where the split starts and how long it is on screen.
#[derive(Clone, Copy)]
struct DividerDrag {
    key: PaneId,
    axis: Axis,
    start: f32,
    total: f32,
}

/// A pane dragged by its bar (its id, its title for what follows the pointer).
#[derive(Clone)]
pub(super) struct PaneDrag(pub(super) PaneId, pub(super) String);

/// "ronnie" typed at a prompt opens it.
const RONNIE_VIDEO: &str = "https://www.youtube.com/watch?v=7Wq9U3ypcDY";

pub struct Shell {
    /// This window's copy of the configuration, shared with the others through `Shared` (see `sync`).
    config: Config,
    /// The configuration as last taken from `Shared` or given to it: what changed here since.
    config_base: Config,
    config_rev: u64,
    /// This window's place among the windows (the first one is the session's main window).
    slot: u64,
    tabs: Vec<Tab>,
    active: usize,
    waker: Waker,
    /// Notices of what went wrong (a session that couldn't be read…), shown in the notifications.
    errors: Vec<String>,
    notifs_open: bool,
    /// When a click outside last closed the notifications: that same click on the bell leaves them closed.
    notifs_closed: Option<Instant>,
    /// The notifications' history page (see shell/notifpage.rs).
    notifs_ui: Option<notifpage::NotifsUi>,
    /// Notices given, into the history at the next second.
    to_log: Vec<notifpage::Logged>,
    /// The pointer over the header's gauges (CPU/GPU/RAM, disk): their details shown.
    load_hover: (bool, bool),
    /// The saved profiles or SSH servers, opened from the island to open one: where.
    island_picker: Option<gpui::Point<gpui::Pixels>>,
    island_shown: bool,
    /// The island's right edge dragged: where the pointer was, and the width then.
    island_drag: Option<(f32, f32)>,
    focus: FocusHandle,
    divider: Option<DividerDrag>,
    /// Rows of the island picked with ⌘ or ⇧, moved together.
    selected_items: Vec<uuid::Uuid>,
    /// The comments shown (issues, pull requests), selectable.
    select_texts: std::cell::RefCell<std::collections::HashMap<String, Entity<crate::ui::selecttext::SelectText>>>,
    /// A drag in a git comparison, and the refresh of the git panel waited for.
    git_drag: Option<gitview::GitDrag>,
    /// The last key given to a tab's file manager.
    files_keys: u64,
    git_timer: bool,
    /// The pane under the pointer in the Obsidienne theme's gallery.
    gallery_hover: Option<PaneId>,
    /// How that theme's panes stand and move (see `shell::pile`).
    theater: pile::Theater,
    /// Its servers' rack.
    rack: rack::Rack,
    /// Its PHP projects' blocks.
    blocks: blocks::Blocks,
    /// Its album's sleeve, on the music page.
    sleeve: sleeve::Sleeve,
    /// Where each split was laid out last frame (its key, its bounds), for dragging its divider.
    split_bounds: std::rc::Rc<std::cell::RefCell<HashMap<PaneId, gpui::Bounds<gpui::Pixels>>>>,
    /// Where each pane of the tab shown is, and all of them together: for a pane dragged by its bar.
    pane_bounds: std::rc::Rc<std::cell::RefCell<HashMap<PaneId, gpui::Bounds<gpui::Pixels>>>>,
    panes_bounds: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    /// The pane dragged by its bar, and where it would go.
    pane_drop: Option<(PaneId, crate::pane::PaneDrop)>,
    last_scrollback_save: Instant,
    scrollback_seq: HashMap<Uuid, u64>,
    search: Option<overlays::Search>,
    confirm: Option<overlays::Confirm>,
    /// A question of an ssh without terminal, or a new host's key.
    ssh_prompt: Option<sshprompt::SshPrompt>,
    menu: Option<panebar::Menu>,
    rename: Option<panebar::Rename>,
    tab_rename: Option<island::TabRename>,
    palette: Option<palette::Palette>,
    /// The settings, shown over the panes, at this page.
    settings_page: Option<settings::Page>,
    /// A shortcut of the settings being recorded.
    shortcut_capture: Option<config::ShortcutAction>,
    /// The recap's rules, in the Claude settings.
    recap_rules: Option<(Entity<super::textarea::TextArea>, gpui::Subscription)>,
    /// A knock sequence being recorded, in the general settings (macOS).
    #[cfg(target_os = "macos")]
    knock_rec: Option<crate::knock::Recording>,
    /// The settings' log, read when shown; scrolled to its end once.
    logs: Option<std::rc::Rc<Vec<crate::log::Entry>>>,
    logs_scroll: gpui::UniformListScrollHandle,
    logs_scrolled: bool,
    /// The settings' editor of config.json.
    config_editor: Option<settings::ConfigEditor>,
    /// A backup window open (export, import, the backup password, the reset, the question at launch).
    backup: Option<backup::BackupDialog>,
    /// SSH servers being shared, or a shared file being imported (see shell/sshshare.rs).
    share: Option<sshshare::ShareDialog>,
    /// The SSH home's filter.
    servers_filter: serverspage::Filter,
    /// Servers lists its databases (else its SSH servers).
    servers_dbs: bool,
    /// The SSH home's groups folded (by name; "" those in no group).
    servers_folded: std::collections::HashSet<String>,
    /// Servers being checked from the SSH home (connected once), since when; those that didn't answer.
    servers_check: HashMap<uuid::Uuid, std::time::Instant>,
    servers_failed: std::collections::HashSet<uuid::Uuid>,
    /// What ssh said of a check that failed.
    servers_why: HashMap<uuid::Uuid, String>,
    /// The SSH home's search field.
    servers_query: Option<(Entity<crate::ui::field::Field>, gpui::Subscription)>,
    backup_subs: Vec<gpui::Subscription>,
    /// The profile or SSH host editor open.
    editor: Option<editors::Editor>,
    editor_subs: Vec<gpui::Subscription>,
    /// The conversations of a pane's Claude button.
    claude_list: Option<claudelist::ClaudeList>,
    /// The dock's Claude: its popup, its conversation.
    assistant: Option<assistant::Assistant>,
    /// Claude Code is on this computer (its button in the panes' bars).
    claude_installed: bool,
    /// Each Claude account's usage (see `claude::account`), read every few seconds.
    usages: Vec<(Option<String>, crate::claude::Usage)>,
    /// The Claude account each pane's Claude Code was started with by Ronnie (None inside: the usual one).
    claude_roots: HashMap<PaneId, Option<String>>,
    usages_read: Option<Instant>,
    /// The path suggestions under the cursor.
    paths: paths::PathState,
    tree: tree::FileTree,
    /// When the startup screen began; None once it is over.
    splash: Option<Instant>,
    /// The images its last frame showed, let go of at the next (the Obsidienne theme's).
    splash_images: Vec<std::sync::Arc<gpui::RenderImage>>,
    /// The tour of the features: at the first launch, or asked again from the settings.
    tour: Option<tour::Tour>,
    /// Dictation to Claude Code (see `dictation`).
    dictating: dictation::Dictating,
    /// A window in no menu (see `keepactive`).
    keep: Option<keepactive::KeepDialog>,
    panel: tree::Panel,
    /// The notices kept until seen, those shown as toasts.
    notices: Vec<notices::Notice>,
    toasts: Vec<notices::Toast>,
    next_notice: u64,
    /// Lines from Claude for new panes, typed once their shell is ready.
    claude_typing: Vec<(PaneId, String, Instant)>,
    /// Claude Code on the SSH servers (see crate::sshclaude).
    ssh_claude: crate::sshclaude::Remote,
    /// Images and files sent to a server to have their paths typed in an SSH pane.
    uploads: Vec<upload::PaneUpload>,
    /// The settings' Subsonic form.
    music_form: Option<settings::MusicForm>,
    /// Closing the window was confirmed (or needed no confirmation).
    close_confirmed: bool,
    /// Where the window is, saved with the session (its normal bounds when maximized).
    window_state: Option<config::WindowState>,
    /// The wallpaper drawn as an image (`backdrop`), with what it was drawn for.
    backdrop: Option<(BackdropKey, std::sync::Arc<gpui::RenderImage>)>,
    /// The one before, under another light (Obsidienne): it fades out.
    backdrop_was: Option<(std::sync::Arc<gpui::RenderImage>, Instant)>,
    /// The live theme's scene (`live`): its clock, its creature, what piles up on the panes, the storm.
    live: live::LiveClock,
    /// The Christmas theme's snow, fairy lights and sleigh: their clock.
    christmas: christmas::Motion,
    /// When the next frame of a toast's bar is due (one asked for at a time).
    toast_frame: Option<Instant>,
    /// The settings closed by this press of the mouse (on the island or the header): the gear, under
    /// it, doesn't open them again.
    settings_closed_by_press: bool,
    /// Ronnie draws the window's frame (its buttons, the band that takes it along): Windows always, Linux
    /// when the system lets it (`ui::open_window` asks for it). Taken at each frame from the window.
    own_frame: bool,
    /// A page shown in place of the tabs.
    page: Option<Page>,
    notes_ui: Option<notespage::NotesUi>,
    track_ui: Option<trackpage::TrackUi>,
    /// What a field of the tracking asked, done at the next frame.
    track_pending: Vec<trackpage::TrackAct>,
    music_ui: Option<musicpage::MusicUi>,
    dev_ui: Option<devpage::DevUi>,
    procs_ui: Option<procspage::ProcsUi>,
    disk_ui: diskpage::DiskUi,
    proj_ui: Option<projpage::ProjUi>,
    /// The windows of the imports of databases (Local's, a .sql file).
    imports: projimports::Imports,
}

/// A block of the header dragged (and its name, on the chip following the pointer).
#[derive(Clone)]
struct HeaderDrag(config::HeaderPart, &'static str);

impl Shell {
    pub fn new(slot: u64, tabs: Vec<SessionTab>, active: usize, window_state: Option<config::WindowState>, errors: Vec<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        let shared = cx.global::<Shared>();
        let (config, config_rev, waker) = (shared.config.clone(), shared.rev, shared.waker.clone());
        let mut shell = Self {
            config_base: config.clone(),
            config,
            config_rev,
            slot,
            tabs: Vec::new(),
            active: 0,
            waker,
            errors,
            notifs_open: false,
            notifs_closed: None,
            notifs_ui: None,
            to_log: Vec::new(),
            load_hover: (false, false),
            island_picker: None,
            island_shown: true,
            island_drag: None,
            focus: cx.focus_handle(),
            divider: None,
            selected_items: Vec::new(),
            select_texts: Default::default(),
            git_drag: None,
            files_keys: 0,
            git_timer: false,
            gallery_hover: None,
            theater: Default::default(),
            rack: Default::default(),
            blocks: Default::default(),
            sleeve: Default::default(),
            split_bounds: Default::default(),
            pane_bounds: Default::default(),
            panes_bounds: Default::default(),
            pane_drop: None,
            last_scrollback_save: Instant::now(),
            scrollback_seq: HashMap::new(),
            search: None,
            confirm: None,
            ssh_prompt: None,
            menu: None,
            rename: None,
            tab_rename: None,
            palette: None,
            settings_page: None,
            shortcut_capture: None,
            recap_rules: None,
            #[cfg(target_os = "macos")]
            knock_rec: None,
            close_confirmed: false,
            logs: None,
            logs_scroll: gpui::UniformListScrollHandle::new(),
            logs_scrolled: false,
            config_editor: None,
            music_form: None,
            notices: Vec::new(),
            toasts: Vec::new(),
            next_notice: 0,
            claude_typing: Vec::new(),
            ssh_claude: Default::default(),
            uploads: Vec::new(),
            backup: None,
            share: None,
            servers_filter: Default::default(),
            servers_dbs: false,
            servers_folded: Default::default(),
            servers_check: HashMap::new(),
            servers_failed: Default::default(),
            servers_why: HashMap::new(),
            servers_query: None,
            editor: None,
            editor_subs: Vec::new(),
            claude_list: None,
            assistant: None,
            claude_installed: crate::claude::installed(),
            page: None,
            notes_ui: None,
            track_ui: None,
            track_pending: Vec::new(),
            music_ui: None,
            dev_ui: None,
            procs_ui: None,
            disk_ui: Default::default(),
            proj_ui: None,
            imports: Default::default(),
            usages: Vec::new(),
            claude_roots: HashMap::new(),
            usages_read: None,
            paths: Default::default(),
            tree: Default::default(),
            splash: None,
            splash_images: Vec::new(),
            tour: None,
            dictating: Default::default(),
            keep: None,
            panel: Default::default(),
            backup_subs: Vec::new(),
            window_state,
            backdrop: None,
            backdrop_was: None,
            live: Default::default(),
            christmas: Default::default(),
            toast_frame: None,
            settings_closed_by_press: false,
            own_frame: cfg!(windows),
        };
        shell.restore_tabs(&tabs, active, cx);
        let moved = shell.take_moving(window, cx);
        if shell.tabs.is_empty() {
            shell.new_tab_in(None, cx);
        }
        shell.show(shell.active, window, cx);
        if let Some(moved) = moved {
            shell.moved_page(moved, window, cx);
        }
        if let Some(page) = settings::Page::from_env() {
            shell.open_settings(Some(page), cx);
        }
        // Development: an editor open at launch (RONNIE_GPUI_EDITOR=host, or profile: the first one).
        if cfg!(debug_assertions) {
            // A test window in front of the others, so that it draws, but the keys left to the app in use.
            #[cfg(target_os = "macos")]
            if std::env::var_os("RONNIE_GPUI_FRONT").is_some() {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                if let Ok(handle) = window.window_handle()
                    && let RawWindowHandle::AppKit(appkit) = handle.as_raw()
                {
                    // SAFETY: the handle points to the live NSView of this window, on the main thread.
                    let view: &objc2_app_kit::NSView = unsafe { appkit.ns_view.cast().as_ref() };
                    if let Some(w) = view.window() {
                        w.orderFrontRegardless();
                    }
                }
            }
            // A saved database connection opened on its view (RONNIE_GPUI_DB, its name).
            if let Some(id) = std::env::var("RONNIE_GPUI_DB").ok().and_then(|n| shell.config.databases.iter().find(|c| c.name == n)).map(|c| c.id) {
                shell.open_item(id, window, cx);
            }
            // The notes page (RONNIE_GPUI_PAGE=notes), with the steps of RONNIE_GPUI_NOTES (see notespage.rs).
            // The tracking page (RONNIE_GPUI_PAGE=track), on a project and a tab, a window open (RONNIE_GPUI_TRACK, see trackpage.rs).
            if std::env::var("RONNIE_GPUI_PAGE").as_deref() == Ok("track") {
                shell.open_track(window, cx);
                if let Ok(steps) = std::env::var("RONNIE_GPUI_TRACK") {
                    shell.track_steps(&steps);
                }
            }
            // The music page (RONNIE_GPUI_PAGE=music), on a place (RONNIE_GPUI_MUSIC: albums, artists, liked,
            // playlists, album:<id>, search:<text>), a radio started (radio) or its list open (picker).
            // The Dev page (RONNIE_GPUI_PAGE=dev), on a tool (RONNIE_GPUI_DEV, see devpage.rs).
            // The PHP projects (RONNIE_GPUI_PAGE=projects), a window open (RONNIE_GPUI_PROJECTS: logs, wp, group).
            if std::env::var("RONNIE_GPUI_PAGE").as_deref() == Ok("projects") {
                shell.open_projects(None, window, cx);
                let first = shell.config.projects.first().map(|p| p.id);
                match (std::env::var("RONNIE_GPUI_PROJECTS").as_deref(), first) {
                    (Ok("logs"), Some(id)) => shell.proj_act(projpage::ProjAct::Logs(id), window, cx),
                    (Ok("group"), Some(id)) => shell.proj_act(projpage::ProjAct::NewGroup(id), window, cx),
                    (Ok("wp"), _) => shell.proj_act(projpage::ProjAct::NewWordPress, window, cx),
                    _ => {}
                }
            }
            // The servers (RONNIE_GPUI_PAGE=servers).
            if std::env::var("RONNIE_GPUI_PAGE").as_deref() == Ok("servers") {
                shell.open_servers(window, cx);
            }
            if std::env::var("RONNIE_GPUI_PAGE").as_deref() == Ok("procs") {
                shell.open_procs(window, cx);
            }
            if std::env::var("RONNIE_GPUI_PAGE").as_deref() == Ok("disk") {
                shell.open_disk(window, cx);
            }
            if std::env::var("RONNIE_GPUI_PAGE").as_deref() == Ok("dev") {
                shell.dev_steps(&std::env::var("RONNIE_GPUI_DEV").unwrap_or_default(), window, cx);
            }
            if std::env::var("RONNIE_GPUI_PAGE").as_deref() == Ok("music") {
                shell.music_steps(&std::env::var("RONNIE_GPUI_MUSIC").unwrap_or_default(), window, cx);
            }
            if std::env::var("RONNIE_GPUI_PAGE").as_deref() == Ok("notes") {
                shell.open_notes(window, cx);
                if let Ok(steps) = std::env::var("RONNIE_GPUI_NOTES") {
                    shell.notes_steps(&steps, window, cx);
                }
            }
            match std::env::var("RONNIE_GPUI_EDITOR").as_deref() {
                Ok("host") => shell.edit_host(shell.config.ssh.first().map(|h| h.id), window, cx),
                Ok("newhost") => shell.edit_host(None, window, cx),
                // The connection editor: on a saved one (RONNIE_GPUI_DB_EDIT, its name), else a new one.
                Ok("dbconn") => {
                    shell.config.settings.sidebar_category = crate::config::Category::Ssh;
                    let id = std::env::var("RONNIE_GPUI_DB_EDIT").ok().and_then(|n| shell.config.databases.iter().find(|c| c.name == n)).map(|c| c.id);
                    shell.edit_db(id, window, cx);
                    if std::env::var_os("RONNIE_GPUI_DB_TEST").is_some() {
                        shell.test_db(window, cx);
                    }
                }
                // The file manager of an SSH tab, on a host that refuses (this computer's side only).
                // A saved host (RONNIE_GPUI_HOST, its name), or an unreachable one.
                Ok("sftp") if let Some(id) = std::env::var("RONNIE_GPUI_HOST").ok().and_then(|n| shell.config.ssh.iter().find(|h| h.name == n)).map(|h| h.id) => {
                    shell.open_item(id, window, cx);
                    shell.toggle_files(shell.active, true, window, cx);
                    // Its terminal (RONNIE_GPUI_OPEN=terminal).
                    if std::env::var("RONNIE_GPUI_OPEN").is_ok_and(|o| o == "terminal") {
                        shell.toggle_files(shell.active, false, window, cx);
                    }
                    // A local file sent into the server's /tmp, its path typed in the terminal (RONNIE_GPUI_UPLOAD).
                    if let Ok(file) = std::env::var("RONNIE_GPUI_UPLOAD") {
                        let pane = shell.tabs[shell.active].focused;
                        shell.upload_to_pane(shell.active, pane, vec![file.into()], false, Some("/tmp".into()), cx);
                    }
                    // A file of the folder opened in the viewer or the preview (RONNIE_GPUI_OPEN=view:… or image:…,
                    // local:… for this computer's side).
                    if let Ok(open) = std::env::var("RONNIE_GPUI_OPEN")
                        && let Some(fm) = shell.tabs[shell.active].files.as_mut().map(|v| &mut v.fm)
                    {
                        let (side, open) = match open.strip_prefix("local:") {
                            Some(rest) => (crate::files::Side::Local, rest.to_owned()),
                            None => (crate::files::Side::Remote, open),
                        };
                        match open.split_once(':') {
                            _ if open == "terminal" => {}
                            Some(("view", name)) => fm.view(side, name),
                            Some(("image", name)) => fm.preview(side, name),
                            _ => {}
                        }
                    }
                }
                Ok("sftp") => {
                    let mut host = crate::ssh::SshHost::new();
                    host.name = "Test".into();
                    host.host = "127.0.0.1".into();
                    host.port = Some(1);
                    host.sftp_local = std::env::current_dir().ok().map(|d| d.display().to_string());
                    let id = host.id;
                    shell.config.ssh.push(host);
                    shell.open_item(id, window, cx);
                    shell.toggle_files(shell.active, true, window, cx);
                }
                Ok(hook @ ("doc" | "docwrap")) => {
                    // A file of long lines (RONNIE_GPUI_DOC), wrapped.
                    let file = if hook == "docwrap" { std::env::var("RONNIE_GPUI_DOC").unwrap_or_default() } else { "src/ui/shell/tree.rs".to_owned() };
                    let path = std::env::current_dir().unwrap_or_default().join(file);
                    shell.open_doc(&path, window, cx);
                    if hook == "docwrap" {
                        let tab = &shell.tabs[shell.active];
                        if let Some(doc) = tab.doc.and_then(|i| tab.docs.get(i)) {
                            doc.editor.update(cx, |e, cx| e.set_wrap(true, cx));
                        }
                    }
                }
                Ok(hook @ ("hostkey" | "password")) => {
                    let (reply, answer) = std::sync::mpsc::channel();
                    std::mem::forget(answer);
                    let text = if hook == "hostkey" {
                        "The authenticity of host 'demo.example (192.0.2.7)' can't be established.\nED25519 key fingerprint is SHA256:mF2pQ0xYk3c7Vb1nR8sT4uW6zA9dE5gH2jK0lN3oP7q.\nThis key is not known by any other names.\nAre you sure you want to continue connecting (yes/no/[fingerprint])?"
                    } else {
                        "deploy@demo.example's password:"
                    };
                    shell.show_ssh_prompt(crate::askpass::Prompt { host: "Demo".into(), text: text.into(), secret: hook == "password", reply }, window, cx);
                }
                Ok("db") => shell.config.settings.sidebar_category = crate::config::Category::Ssh,
                Ok("ssh") => shell.config.settings.sidebar_category = crate::config::Category::Ssh,
                Ok("files") => {
                    shell.config.settings.sidebar_category = crate::config::Category::Local;
                    shell.panel = tree::Panel::Files;
                    shell.tabs[shell.active].root = Some(std::env::current_dir().unwrap_or_default());
                    shell.tree.expanded.insert(std::env::current_dir().unwrap_or_default().join("src"));
                    // An operation of the tree's menu (RONNIE_GPUI_TREE_OP=sizes:src, move:…, chmod:…).
                    if let Some((op, rel)) = std::env::var("RONNIE_GPUI_TREE_OP").ok().as_deref().and_then(|o| o.split_once(':')).map(|(a, b)| (a.to_owned(), b.to_owned())) {
                        let path = vec![std::env::current_dir().unwrap_or_default().join(rel)];
                        let op = match op.as_str() {
                            "sizes" => Some(crate::files::TreeOp::Sizes(path)),
                            "move" => Some(crate::files::TreeOp::Move(path)),
                            "chmod" => Some(crate::files::TreeOp::Permissions(path)),
                            _ => None,
                        };
                        if let Some(op) = op {
                            shell.tree_action(tree::TreeAction::Op(op), window, cx);
                        }
                    }
                }
                Ok(hook @ ("git" | "gitdiff" | "gitlog" | "gitpulls" | "gitissues")) => {
                    shell.config.settings.sidebar_category = crate::config::Category::Local;
                    shell.panel = tree::Panel::Git;
                    shell.tabs[shell.active].root = Some(std::env::current_dir().unwrap_or_default());
                    if matches!(hook, "gitlog" | "gitpulls" | "gitissues") {
                        let hook = hook.to_owned();
                        cx.spawn_in(window, async move |this, cx| {
                            cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                            let _ = this.update_in(cx, |this, window, cx| this.debug_git_mode(&hook, window, cx));
                        })
                        .detach();
                    }
                    if hook == "gitdiff" {
                        // Once the changes are read: the first one compared.
                        cx.spawn_in(window, async move |this, cx| {
                            cx.background_executor().timer(std::time::Duration::from_millis(2500)).await;
                            let _ = this.update_in(cx, |this, window, cx| this.debug_pick_change(window, cx));
                        })
                        .detach();
                    }
                }
                Ok("profile") => {
                    if let Some(id) = shell.config.profiles.first().map(|p| p.id) {
                        shell.edit_profile(id, window, cx);
                    }
                }
                _ => {}
            }
        }
        // The main window (the first one opened, not those restored with it nor opened later): its
        // startup screen, the tour, the questions asked at launch.
        if !std::mem::replace(&mut cx.global_mut::<Shared>().main_opened, true) {
            // The music playing when Ronnie quit, back in the player, paused.
            let server = musicdata::configured_server(&shell.config.settings);
            cx.global_mut::<Shared>().music.player.take_up(server);
            // Files dragged out of the window, onto a Linux file manager: its window (X11), its display (Wayland).
            // Linux only: GPUI 0.2's display handle is unimplemented!() on Windows (Ronnie crashed at launch).
            #[cfg(all(unix, not(target_os = "macos")))]
            if crate::ui::window_handles() {
                use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
                if let (Ok(w), Ok(d)) = (HasWindowHandle::window_handle(window), HasDisplayHandle::display_handle(window)) {
                    crate::dragout::init(w.as_raw(), d.as_raw());
                }
            }
            // Its startup screen (not when a page or an editor is opened for development).
            let dev = cfg!(debug_assertions) && (std::env::var_os("RONNIE_GPUI_SETTINGS").is_some() || std::env::var_os("RONNIE_GPUI_EDITOR").is_some());
            shell.splash = splash::start(shell.config.settings.splash && !dev);
            // The tour first, when not seen yet, then the questions asked at launch.
            shell.tour_at_launch(window, cx);
            if cfg!(debug_assertions) && let Some(step) = std::env::var("RONNIE_GPUI_TOUR").ok().and_then(|s| s.parse::<usize>().ok()) {
                shell.tour_dev(step);
            }
            // Development: a command typed in the first tab, then the tab moved to a new window (or, with
            // page / files, the notes or the tab's files opened in one).
            if cfg!(debug_assertions) && std::env::var_os("RONNIE_GPUI_MOVE").is_some() {
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(p) = this.tabs.first().and_then(|t| t.panes.values().next().cloned()) {
                            p.update(cx, |p, _| p.term.type_text("echo moved-ok\r"));
                        }
                    });
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let what = std::env::var("RONNIE_GPUI_MOVE").unwrap_or_default();
                    let _ = this.update_in(cx, |this, window, cx| match what.as_str() {
                        "page" => this.page_to_new_window(Some(Page::Notes), cx),
                        "files" => this.files_to_new_window(0, cx),
                        _ => this.tab_to_new_window(0, window, cx),
                    });
                })
                .detach();
            }
            if cfg!(debug_assertions) && std::env::var_os("RONNIE_GPUI_KEEP").is_some() {
                shell.open_keep(window, cx);
            }
        }

        // Saved every second when something changed; the screens of the terminals every minute.
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let done = this.update_in(cx, |this, window, cx| {
                    this.sync(cx);
                    this.read_usages();
                    this.claude_tick(window, cx);
                    this.tell(window, cx);
                    this.projects_tick(cx);
                    // Outside the window: the Claude button over Teams, the browser's extension (its files, Outlook's host).
                    let s = &this.config.settings;
                    let (on, lang, theme) = (s.teams_claude, s.language, s.theme.clone());
                    cx.global_mut::<Shared>().assist.tick(on, lang, &theme);
                    // Declared anyway: the new tab keeps its settings through it (Claude checks the setting).
                    crate::outlook::sync(true);
                    crate::outlook::keep(&theme, &s.wallpaper);
                    #[cfg(target_os = "macos")]
                    crate::knock::write_settings(&s.knock);
                    crate::awake::configure(&this.config.settings.keep_active);
                });
                if done.is_err() {
                    break;
                }
            }
        })
        .detach();
        // Quitting: every window gives its tabs, each saves what it has then (the last one all).
        cx.on_app_quit(|this, cx| {
            // What plays, taken up (paused) at the next start.
            cx.global::<Shared>().music.player.save_resume();
            this.save_scrollbacks(true, cx);
            this.sync(cx);
            let errors = cx.global_mut::<Shared>().save();
            this.errors.extend(errors);
            async {}
        })
        .detach();
        // A window closed while others stay: its tabs leave the session. The last one keeps them
        // (closing it quits).
        cx.on_release(move |this, cx| {
            this.save_scrollbacks(true, cx);
            let shared = cx.global_mut::<Shared>();
            if !shared.quitting && shared.windows.len() > 1 {
                shared.windows.remove(&slot);
            }
            let _ = shared.save();
        })
        .detach();
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| this.update(cx, |this, cx| this.should_close(window, cx)).unwrap_or(true));
        shell
    }

    fn restore_tabs(&mut self, tabs: &[SessionTab], active: usize, cx: &mut Context<Self>) {
        for tab in tabs {
            // A profile tab starts from its profile: it may have been edited in config.json since.
            let profile = tab.profile.and_then(|id| self.config.profiles.iter().find(|p| p.id == id));
            let state = profile.map_or_else(|| tab.tab.clone(), |p| p.tab.clone());
            let profile = profile.map(|p| p.id);
            self.open_tab(&state, profile, cx);
            if let Some(last) = self.tabs.last_mut() {
                last.ssh = tab.ssh.filter(|id| self.config.ssh.iter().any(|h| h.id == *id));
                last.db = tab.db.filter(|id| self.config.databases.iter().any(|c| c.id == *id));
                // A database tab opens on its view.
                last.show_files = last.db.is_some();
            }
        }
        self.active = active.min(self.tabs.len().saturating_sub(1));
    }

    fn open_tab(&mut self, state: &TabState, profile: Option<Uuid>, cx: &mut Context<Self>) {
        let mut tab = Tab::new(Node::Leaf(0));
        tab.layout = Self::build(&state.layout, &mut tab, cx);
        tab.focused = tab.layout.leaves().get(state.focused).copied().unwrap_or_else(|| tab.layout.first_leaf());
        tab.pending = tab.layout.leaves();
        tab.name = state.name.clone();
        tab.color = state.color;
        tab.root = state.root.clone();
        tab.profile = profile;
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
    }

    /// A saved layout as a tree of fresh pane ids, each pane's saved state put in `tab`.
    fn build(layout: &Layout, tab: &mut Tab, cx: &mut gpui::App) -> Node {
        match layout {
            Layout::Pane { cwd, history, name, startup, node } => {
                let id = new_pane_id(cx);
                if let Some(cwd) = cwd {
                    tab.cwds.insert(id, cwd.clone());
                }
                if let Some(h) = history {
                    tab.histories.insert(id, *h);
                }
                if let Some(n) = name {
                    tab.names.insert(id, n.clone());
                }
                if let Some(s) = startup {
                    tab.startup.insert(id, s.clone());
                }
                if let Some(v) = node {
                    tab.nodes.insert(id, v.clone());
                }
                Node::Leaf(id)
            }
            Layout::Split { axis, ratio, a, b } => Node::Split { axis: *axis, ratio: ratio.clamp(0.1, 0.9), a: Box::new(Self::build(a, tab, cx)), b: Box::new(Self::build(b, tab, cx)) },
        }
    }

    /// What a new pane of tab `index` runs: an ssh session for SSH tabs, the user's shell otherwise.
    /// The loader shown while an SSH session of this tab connects.
    fn connecting_for(&self, index: usize) -> Option<crate::ui::pane::Connecting> {
        let id = self.tabs.get(index)?.ssh?;
        let host = self.config.ssh.iter().find(|h| h.id == id)?;
        let t = self.config.settings.language.strings();
        Some(crate::ui::pane::Connecting { title: t.ssh_connecting_to.replace("{name}", &host.name), address: host.address(), slow: t.ssh_connecting_slow, since: Instant::now() })
    }

    fn launch_for(&self, index: usize) -> Option<crate::ssh::Launch> {
        let id = self.tabs.get(index)?.ssh?;
        Some(self.config.ssh.iter().find(|h| h.id == id)?.session_command())
    }

    /// Starts the shells of a tab's panes that haven't run yet.
    fn start_pending(&mut self, index: usize, cx: &mut Context<Self>) {
        let launch = self.launch_for(index);
        let connecting = self.connecting_for(index);
        let restore = self.config.settings.restore_scrollback;
        let restored = self.config.settings.language.strings().scrollback_restored;
        let waker = self.waker.clone();
        let mut failed = Vec::new();
        let Some(tab) = self.tabs.get_mut(index) else { return };
        for id in std::mem::take(&mut tab.pending) {
            let history = *tab.histories.entry(id).or_insert_with(Uuid::new_v4);
            if launch.is_none() {
                crate::node::set_pane(history, tab.nodes.get(&id).map(String::as_str));
            }
            let restore = restore
                .then(|| crate::shell::scrollback_path(history).and_then(|p| std::fs::read(p).ok()))
                .flatten()
                .filter(|b| crate::terminal::has_text(b))
                .map(|mut bytes| {
                    bytes.extend_from_slice(format!("\x1b[0;2m── {restored} ──\x1b[0m\r\n").as_bytes());
                    bytes
                });
            match Terminal::local(&waker, tab.cwds.get(&id).map(PathBuf::as_path), launch.as_ref(), crate::shell::history_path(history).as_deref(), restore.as_deref()) {
                Ok(mut term) => {
                    term.remote = launch.is_some();
                    let connecting = connecting.clone();
                    let pane = cx.new(|cx| {
                        let mut pane = TermPane::new(term, cx);
                        pane.connecting = connecting;
                        pane
                    });
                    tab.panes.insert(id, pane);
                    if tab.startup.contains_key(&id) {
                        tab.startup_due.insert(id, Instant::now());
                    }
                }
                Err(e) => failed.push(format!("{e:#}")),
            }
        }
        self.errors.extend(failed);
        self.allow_ssh_panes(index, cx);
    }

    /// Lets the ssh processes of tab `index` get their host's saved password.
    fn allow_ssh_panes(&self, index: usize, cx: &Context<Self>) {
        let Some(tab) = self.tabs.get(index) else { return };
        let Some(host) = self.config.ssh.iter().find(|h| Some(h.id) == tab.ssh) else { return };
        for pane in tab.panes.values() {
            if let Some(pid) = pane.read(cx).term.pid() {
                cx.global::<Shared>().askpass.allow(pid, host);
            }
        }
    }

    /// Shows tab `index`, its shells started, its focused pane given the keyboard.
    pub(super) fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.seen = Some(Instant::now());
        }
        self.active = index;
        self.tabs[index].seen = Some(Instant::now());
        self.page = None;
        self.start_pending(index, cx);
        self.focus_pane(window, cx);
        cx.notify();
    }

    fn focus_pane(&self, window: &mut Window, cx: &Context<Self>) {
        // The gallery's terminals are pictures: the keys go to the window, to pick one.
        if self.in_gallery() {
            window.focus(&self.focus);
            return;
        }
        if let Some(pane) = self.tabs.get(self.active).and_then(|t| t.panes.get(&t.focused)) {
            window.focus(&pane.read(cx).focus);
        }
    }

    /// A new local tab, its terminal in `cwd`.
    fn new_tab_in(&mut self, cwd: Option<PathBuf>, cx: &mut Context<Self>) {
        let id = new_pane_id(cx);
        let mut tab = Tab::new(Node::Leaf(id));
        if let Some(cwd) = cwd {
            tab.cwds.insert(id, cwd);
        }
        if let Some(node) = self.config.settings.node_default.clone().filter(|v| crate::node::is_installed(v)) {
            tab.nodes.insert(id, node);
        }
        tab.pending = vec![id];
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.start_pending(self.active, cx);
    }

    fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Starts in the directory of the terminal in front, when it is a local one.
        let cwd = self.tabs.get(self.active).filter(|t| t.ssh.is_none()).and_then(|t| t.panes.get(&t.focused)).and_then(|p| p.read(cx).term.cwd());
        self.new_tab_in(cwd, cx);
        self.show(self.active, window, cx);
    }

    /// Splits the focused pane of the tab shown: a new terminal on its `side`.
    fn split(&mut self, side: Direction, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        let Some(focused) = self.tabs.get(index).map(|t| t.focused) else { return };
        let Some(id) = self.split_in(index, focused, side, cx) else { return };
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.focused = id;
        }
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// Pane `of` of tab `index` split, its new neighbour started (the focus left where it is).
    fn split_in(&mut self, index: usize, of: PaneId, side: Direction, cx: &mut Context<Self>) -> Option<PaneId> {
        let launch = self.launch_for(index);
        let id = new_pane_id(cx);
        let tab = self.tabs.get_mut(index)?;
        let focused = of;
        let cwd = if launch.is_none() { tab.panes.get(&focused).and_then(|p| p.read(cx).term.cwd()) } else { None };
        if !tab.layout.split(focused, id, side) {
            return None;
        }
        if let Some(cwd) = cwd {
            tab.cwds.insert(id, cwd);
        }
        if let Some(node) = tab.nodes.get(&focused).cloned() {
            tab.nodes.insert(id, node);
        }
        tab.pending.push(id);
        self.start_pending(index, cx);
        Some(id)
    }

    /// Closes the focused pane (asking first when a program runs in it).
    fn close_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(self.active) else { return };
        let what = if tab.layout.leaves().len() <= 1 { Closing::Tab(self.active) } else { Closing::Pane(self.active, tab.focused) };
        self.request_close(what, window, cx);
    }

    /// Closes a pane; the tab with it when it was the last one.
    fn remove_pane(&mut self, index: usize, id: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(index) else { return };
        if tab.layout.leaves().len() <= 1 {
            self.close_tab(index, window, cx);
            return;
        }
        // A named pane (or one with startup commands) can be reopened.
        if tab.ssh.is_none() && tab.db.is_none() && (tab.names.contains_key(&id) || tab.startup.contains_key(&id)) {
            if let Some(cwd) = tab.panes.get(&id).and_then(|p| p.read(cx).term.cwd()) {
                tab.cwds.insert(id, cwd);
            }
            let saved = tab.layout_of(&Node::Leaf(id));
            let closed = &mut cx.global_mut::<Shared>().closed_panes;
            closed.push(saved);
            if closed.len() > config::MAX_CLOSED_PANES {
                closed.remove(0);
            }
        }
        let Some(tab) = self.tabs.get_mut(index) else { return };
        tab.layout.remove(id);
        tab.panes.remove(&id);
        tab.pending.retain(|p| *p != id);
        tab.startup_due.remove(&id);
        if tab.focused == id {
            tab.focused = tab.layout.first_leaf();
        }
        if tab.zoomed.is_some_and(|(z, _)| z == id) {
            tab.zoomed = None;
        }
        self.focus_pane(window, cx);
        cx.notify();
    }

    pub(super) fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let mut tab = self.tabs.remove(index);
        let state = tab.state(cx);
        let closed = &mut cx.global_mut::<Shared>().closed;
        closed.push(SessionTab { profile: tab.profile, ssh: tab.ssh, db: tab.db, tab: state });
        if closed.len() > config::MAX_CLOSED {
            closed.remove(0);
        }
        if self.tabs.is_empty() {
            self.new_tab_in(None, cx);
        }
        let next = if index > 0 { index - 1 } else { 0 }.min(self.tabs.len() - 1);
        self.show(next, window, cx);
    }

    fn reopen_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = cx.global_mut::<Shared>().closed.pop() else { return };
        let profile = tab.profile.filter(|id| self.config.profiles.iter().any(|p| p.id == *id));
        let state = profile.and_then(|id| self.config.profiles.iter().find(|p| p.id == id)).map_or_else(|| tab.tab.clone(), |p| p.tab.clone());
        self.open_tab(&state, profile, cx);
        if let Some(last) = self.tabs.last_mut() {
            last.ssh = tab.ssh;
            last.db = tab.db;
        }
        self.show(self.tabs.len() - 1, window, cx);
    }

    fn move_focus(&mut self, dir: Direction, window: &mut Window, cx: &mut Context<Self>) {
        let rects = self.pane_rects(cx);
        let piled = self.piled();
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        // In a pile only the front one has its place on screen.
        let next = if piled { pile::neighbor(&tab.layout.leaves(), tab.focused, dir) } else { crate::pane::neighbor(&rects, tab.focused, dir) };
        if let Some(id) = next {
            tab.focused = id;
            self.focus_pane(window, cx);
            cx.notify();
        }
    }

    /// Where each pane of the tab shown is on screen (its grid), for moving between them.
    fn pane_rects(&self, cx: &gpui::App) -> Vec<(PaneId, crate::pane::Sides)> {
        let Some(tab) = self.tabs.get(self.active) else { return Vec::new() };
        tab.panes
            .iter()
            .map(|(id, p)| {
                let t = &p.read(cx).term;
                let (cols, rows) = t.grid_size();
                let [x, y] = t.grid_origin;
                (*id, crate::pane::Sides { left: x, top: y, right: x + cols as f32 * t.cell[0], bottom: y + rows as f32 * t.cell[1] })
            })
            .collect()
    }

    /// The settings open: a press on the island or the header (a tab, a category, the resources…)
    /// closes them, as one goes elsewhere. Set on each part that blocks the pointer (`occlude`: what's
    /// under it doesn't see the press).
    fn settings_closer(&self, cx: &mut Context<Self>) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
            this.settings_closed_by_press = this.settings_page.take().is_some();
            if this.settings_closed_by_press {
                cx.notify();
            }
        })
    }

    /// The header and the background take the window along: Windows and Linux drawing its frame (no title
    /// bar of the system's), macOS (only its thin band at the top did).
    fn drags_window(&self) -> bool {
        self.own_frame || cfg!(target_os = "macos")
    }

    /// No title bar of the system's (Windows, Linux drawing its own frame; macOS, whose own is a thin band): `d` takes the window along when
    /// pressed, as a title bar (a double click maximizes or restores it), where nothing sits on it: what
    /// does blocks the pointer (`occlude`). Not while a menu or a popup is open, whose rows over it would
    /// take the window along. Windows: a window control area, the system's own move; where its hit test
    /// misses (the press reaches Ronnie), the move is asked for at the press.
    fn window_drag<E: InteractiveElement>(&self, d: E) -> E {
        let popup = self.menu.is_some() || self.palette.is_some() || self.assistant.as_ref().is_some_and(|a| a.is_open()) || self.claude_list.is_some();
        if !self.drags_window() || popup {
            return d;
        }
        d.window_control_area(gpui::WindowControlArea::Drag).on_mouse_down(MouseButton::Left, |ev: &gpui::MouseDownEvent, window, cx| {
            cx.stop_propagation();
            if ev.click_count == 2 {
                // macOS: as the system's settings say (fill the screen, or into the Dock).
                if cfg!(target_os = "macos") { window.titlebar_double_click() } else { window.zoom_window() }
            } else {
                lights::begin_window_move(window);
            }
        })
    }

    /// A new window, a little offset from this one.
    fn new_window(&mut self, cx: &mut Context<Self>) {
        let at = self.window_state.map(|w| config::WindowState { x: w.x + 36.0, y: w.y + 36.0, maximized: false, fullscreen: false, ..w });
        super::open_window(Vec::new(), 0, at, Vec::new(), cx);
    }

    fn toggle_zoom(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        let count = tab.layout.leaves().len();
        let id = tab.focused;
        tab.zoomed = match tab.zoomed {
            Some((z, _)) if z == id => None,
            _ if count > 1 => Some((id, count)),
            _ => None,
        };
        cx.notify();
    }

    /// The app's shortcuts (Settings › Shortcuts), before the terminal gets the key.
    /// Enter in the focused pane, looked at first: true when it is held back (see `on_key`).
    fn enter_held(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let index = self.active;
        let Some(tab) = self.tabs.get(index) else { return false };
        let (id, local) = (tab.focused, tab.ssh.is_none());
        let Some(pane) = tab.panes.get(&id).cloned() else { return false };
        if !pane.read(cx).focus.is_focused(window) || pane.read(cx).term.scrolled_back() {
            return false;
        }
        let line = pane.read(cx).term.typed_input().filter(|_| local).or_else(|| (!local).then(|| pane.read(cx).term.guess_prompt_input()).flatten()).map(|(l, _)| l);
        let Some(line) = line else { return false };
        // "ronnie" + Enter: the line erased (Ctrl+U), the video opened.
        if line.trim().eq_ignore_ascii_case("ronnie") {
            pane.update(cx, |p, _| p.term.type_text("\x15"));
            crate::terminal::open_url(RONNIE_VIDEO);
            return true;
        }
        if !self.config.settings.metal_guard {
            return false;
        }
        let Some(danger) = crate::guard::check(&line, !local) else { return false };
        self.confirm = Some(overlays::Confirm::Guard { tab: index, pane: id, line, danger });
        window.focus(&self.focus);
        cx.notify();
        true
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.global_mut::<Shared>().recap.input = Instant::now();
        // A live theme: the keys clear the panes, and their rhythm draws the creature.
        self.live.key();
        // A key skips the startup screen.
        if self.skip_splash(cx) {
            cx.stop_propagation();
            return;
        }
        if self.tour_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.keep_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        // Its window open: nothing goes to the terminals.
        if self.keep.is_some() {
            cx.stop_propagation();
            return;
        }
        if self.capture_shortcut(ev, cx) {
            cx.stop_propagation();
            return;
        }
        if self.ssh_prompt_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.ssh_prompt.is_some() {
            return;
        }
        let k = &ev.keystroke;
        // A backup window (or a question at launch): Escape closes it, nothing goes to the terminals.
        if self.backup.is_some() {
            if k.key == "escape" {
                self.close_backup(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        // A question asked: Enter answers yes (no when closing what runs: the safe answer), Escape
        // no, nothing else goes through.
        if self.confirm.is_some() {
            let closing = matches!(self.confirm, Some(overlays::Confirm::Close { .. }));
            match k.key.as_str() {
                "enter" => self.answer(!closing, window, cx),
                "escape" => self.answer(false, window, cx),
                _ => {}
            }
            cx.stop_propagation();
            return;
        }
        // Enter at a pane's prompt: "ronnie" is not for the shell; a destructive command waits for a
        // confirmation (the metal guard).
        if self.path_key(ev, window, cx) || self.password_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        if k.key == "enter" && !k.modifiers.modified() && self.enter_held(window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.menu.is_some() && k.key == "escape" {
            self.menu = None;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        // The notes shown: their keys (⌘ B, ⌘ I, ⌘ F, ⌘ W, ⌘ E).
        if self.notes_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        // The file manager shown: its keys (delete, rename, open...).
        if self.files_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        // A file shown: its keys (save, search, go to line...).
        if self.doc_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.gallery_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        let s = self.config.settings.shortcuts.clone();
        let hit = |sc: &config::Shortcut| keys::matches(sc, k);
        let doc_shown = self.shown_doc().is_some();
        let handled = if doc_shown && hit(&s.close_pane) {
            self.close_shown_doc(window, cx)
        } else if hit(&s.dictate) {
            self.dictate_shortcut(cx);
            true
        } else if hit(&s.toggle_files) {
            let ssh = self.tabs.get(self.active).filter(|t| t.ssh.is_some() || t.db.is_some()).map(|t| (t.doc.is_some() || t.show_diff, t.show_files));
            // An SSH tab: from a file back to where it was opened, else its terminal ↔ its files.
            if let Some((doc, files)) = ssh {
                if doc {
                    self.toggle_docs(window, cx);
                } else {
                    self.toggle_files(self.active, !files, window, cx);
                }
            // From a file to the terminals and back; without files, the island's tree.
            } else if !self.toggle_docs(window, cx) {
                self.config.settings.sidebar_category = crate::config::Category::Local;
                self.panel = if self.panel == tree::Panel::Files { tree::Panel::Tabs } else { tree::Panel::Files };
                cx.notify();
            }
            true
        } else if hit(&s.open_settings) || keys::matches(&config::Shortcut::command(','), k) {
            self.open_settings(None, cx);
            true
        } else if keys::matches(&config::Shortcut::command('K'), k) {
            self.open_palette(window, cx);
            true
        } else if hit(&s.new_window) {
            self.new_window(cx);
            true
        // ⌘ + / − / 0 zoomed the whole interface with egui; GPUI has no zoom: the terminals' text, as
        // ⌘ ⌥ + / − / 0 do.
        } else if hit(&s.text_bigger) || hit(&s.zoom_in) {
            self.text_by(1.0, cx);
            true
        } else if hit(&s.text_smaller) || hit(&s.zoom_out) {
            self.text_by(-1.0, cx);
            true
        } else if hit(&s.text_reset) || hit(&s.zoom_reset) {
            self.text_by(0.0, cx);
            true
        } else if hit(&s.find_text) && self.page == Some(Page::Music) {
            self.music_focus_search(window, cx);
            true
        } else if hit(&s.find_text) {
            self.open_search(true, window, cx);
            true
        } else if hit(&s.find_commands) {
            self.open_search(false, window, cx);
            true
        } else if hit(&s.new_tab) {
            self.new_tab(window, cx);
            true
        } else if hit(&s.close_pane) {
            self.close_pane(window, cx);
            true
        } else if hit(&s.split_right) {
            self.split(Direction::Right, window, cx);
            true
        } else if hit(&s.split_down) {
            self.split(Direction::Down, window, cx);
            true
        } else if hit(&s.reopen_tab) {
            self.reopen_tab(window, cx);
            true
        } else if hit(&s.clear_pane) {
            if let Some(p) = self.tabs.get(self.active).and_then(|t| t.panes.get(&t.focused)) {
                p.update(cx, |p, cx| {
                    p.term.clear();
                    cx.notify();
                });
            }
            true
        } else if hit(&s.toggle_notes) {
            self.toggle_notes(window, cx);
            true
        } else if hit(&s.toggle_sidebar) {
            self.island_shown = !self.island_shown;
            cx.notify();
            true
        } else if hit(&s.zoom_pane) {
            self.toggle_zoom(cx);
            true
        } else {
            false
        };
        if handled {
            cx.stop_propagation();
            return;
        }
        let m = &k.modifiers;
        let command = if cfg!(target_os = "macos") { m.platform && !m.control } else { m.control && m.shift };
        // ⌘ 1 … ⌘ 9: the tabs (⌘ 9 the last one).
        if command && !m.alt && k.key.len() == 1 && let Some(d) = k.key.chars().next().and_then(|c| c.to_digit(10)).filter(|d| *d >= 1) {
            let index = if d == 9 { self.tabs.len().saturating_sub(1) } else { d as usize - 1 };
            if index < self.tabs.len() {
                self.show(index, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        // ⌘ ← ↑ → ↓ with Alt (Ctrl+Alt elsewhere): to the pane on that side.
        let move_mods = if cfg!(target_os = "macos") { m.platform && m.alt } else { m.control && m.alt };
        if move_mods {
            let dir = match k.key.as_str() {
                "left" => Some(Direction::Left),
                "right" => Some(Direction::Right),
                "up" => Some(Direction::Up),
                "down" => Some(Direction::Down),
                _ => None,
            };
            if let Some(dir) = dir {
                self.move_focus(dir, window, cx);
                cx.stop_propagation();
            }
        }
        if cfg!(target_os = "macos") && m.platform && k.key == "q" {
            self.request_close(Closing::Quit, window, cx);
            cx.stop_propagation();
        }
    }

    /// Quitting: the screens and the tabs given, for what is written then (the backup on closing).
    pub(super) fn save_for_exit(&mut self, cx: &mut Context<Self>) {
        self.save_scrollbacks(true, cx);
        self.sync(cx);
    }

    /// Writes the session (and the config) when they changed; the terminals' screens now and then.
    fn sync(&mut self, cx: &mut Context<Self>) {
        // Startup commands, typed once the shell shows its prompt.
        for tab in &mut self.tabs {
            let local = tab.ssh.is_none();
            let due: Vec<(PaneId, Instant)> = tab.startup_due.iter().map(|(k, v)| (*k, *v)).collect();
            for (id, since) in due {
                let Some(pane) = tab.panes.get(&id) else { continue };
                let ready = pane.read(cx).term.ready_for_commands(since.elapsed(), local);
                if ready {
                    let commands: String = tab.startup.get(&id).map(|c| c.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| format!("{l}\r")).collect()).unwrap_or_default();
                    pane.update(cx, |p, _| p.term.type_text(&commands));
                    tab.startup_due.remove(&id);
                } else if since.elapsed() > Duration::from_secs(60) {
                    tab.startup_due.remove(&id);
                }
            }
        }
        // A shell that never showed up (Windows, PowerShell at times): started again, once, as "Relaunch
        // the shell" would.
        if cfg!(windows) {
            let mut stalled = Vec::new();
            for (index, tab) in self.tabs.iter().enumerate() {
                if tab.ssh.is_some() || tab.db.is_some() {
                    continue;
                }
                for (id, pane) in &tab.panes {
                    if !tab.stall_restarted.contains(id)
                        && let Some(head) = pane.read(cx).term.stalled(SHELL_STALL)
                    {
                        crate::log::info(&format!("shell silent after {}s, started again; it sent: {head}", SHELL_STALL.as_secs()));
                        stalled.push((index, *id, tab.startup_due.contains_key(id)));
                    }
                }
            }
            for (index, id, startup) in stalled {
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.stall_restarted.insert(id);
                }
                self.relaunch(index, id, startup, cx);
            }
        }
        if self.last_scrollback_save.elapsed() >= Duration::from_secs(60) {
            self.save_scrollbacks(false, cx);
        }
        let mut tabs = Vec::with_capacity(self.tabs.len());
        for tab in &mut self.tabs {
            if let Some(host) = tab.ssh.and_then(|id| self.config.ssh.iter().find(|h| h.id == id)) {
                tab.name = Some(host.name.clone());
                tab.color = host.color;
            }
            if let Some(c) = tab.db.and_then(|id| self.config.databases.iter().find(|c| c.id == id)) {
                tab.name = Some(c.name.clone());
                tab.color = c.color;
            }
            let state = tab.state(cx);
            if let Some(id) = tab.profile {
                match self.config.profiles.iter_mut().find(|p| p.id == id) {
                    Some(p) => p.tab = state.clone(),
                    None => tab.profile = None,
                }
            }
            tabs.push(SessionTab { profile: tab.profile, ssh: tab.ssh, db: tab.db, tab: state });
        }
        self.share_config(cx);
        let slot = self.slot;
        let shared = cx.global_mut::<Shared>();
        shared.windows.insert(slot, config::SessionWindow { tabs, active: self.active, window: self.window_state });
        // The first window writes the session, with every window's tabs, and the configuration;
        // it reads the configuration again when edited elsewhere.
        if shared.windows.keys().next() == Some(&slot) {
            let mut errors = shared.save();
            errors.append(&mut shared.errors);
            self.errors.extend(errors);
            if let Some(e) = cx.global_mut::<Shared>().reload_if_edited() {
                self.errors.push(e);
            }
        }
    }

    /// The configuration changed here: given to the other windows; changed elsewhere: taken.
    fn share_config(&mut self, cx: &mut Context<Self>) {
        let shared = cx.global_mut::<Shared>();
        if self.config != self.config_base {
            shared.config = self.config.clone();
            shared.rev += 1;
        } else if shared.rev != self.config_rev {
            let config = shared.config.clone();
            self.config_rev = shared.rev;
            self.apply_config(config, cx);
            return;
        } else {
            return;
        }
        self.config_rev = shared.rev;
        self.config_base = self.config.clone();
    }

    /// A configuration from elsewhere (another window, the file edited): the look, the terminals and
    /// the tabs follow it.
    fn apply_config(&mut self, config: Config, cx: &mut Context<Self>) {
        let (before, after) = (&self.config.settings, &config.settings);
        let fonts = before.ui_font != after.ui_font || before.mono_font != after.mono_font;
        if fonts {
            crate::ui::set_fonts(after);
        }
        if fonts || before.theme != after.theme || before.font_size != after.font_size || before.wallpaper != after.wallpaper || before.shortcuts != after.shortcuts || before.clipboard_from_programs != after.clipboard_from_programs {
            let theme = crate::theme::Preset::find(&after.theme).theme();
            cx.set_global(Look::new(theme, &config));
        }
        if before.scrollback != after.scrollback {
            self.set_scrollback(after.scrollback, cx);
        }
        for tab in &mut self.tabs {
            if let Some(p) = tab.profile.and_then(|id| config.profiles.iter().find(|p| p.id == id)) {
                // An edited name and color show on the open tab right away.
                tab.name = p.tab.name.clone();
                tab.color = p.tab.color;
            } else {
                tab.profile = None;
            }
        }
        self.config_base = config.clone();
        self.config = config;
        cx.notify();
    }

    /// The scrollback of new terminals and of those open.
    pub(super) fn set_scrollback(&self, lines: usize, cx: &mut Context<Self>) {
        let lines = lines.clamp(*config::SCROLLBACK_LINES.start(), *config::SCROLLBACK_LINES.end());
        crate::terminal::set_default_scrollback(lines);
        for pane in self.tabs.iter().flat_map(|t| t.panes.values()) {
            pane.read(cx).term.set_scrollback(lines);
        }
    }

    fn save_scrollbacks(&mut self, force: bool, cx: &gpui::App) {
        self.last_scrollback_save = Instant::now();
        if !self.config.settings.restore_scrollback || cx.global::<Shared>().read_only {
            return;
        }
        for tab in &self.tabs {
            for (pane, view) in &tab.panes {
                let Some(&id) = tab.histories.get(pane) else { continue };
                let term = &view.read(cx).term;
                let seq = term.output_seq();
                if !force && self.scrollback_seq.get(&id) == Some(&seq) {
                    continue;
                }
                if let Some(bytes) = term.dump(SCROLLBACK_SAVED) {
                    self.scrollback_seq.insert(id, seq);
                    crate::shell::save_scrollback(id, &bytes);
                }
            }
        }
    }
}

// ---------------------------------------------------------------- drawing

fn glass_panel(g: &Glass) -> gpui::Div {
    if g.obsidian {
        return obsidian::slab(g);
    }
    div().bg(g.panel).border_1().border_color(g.edge).shadow(vec![BoxShadow { color: hex(0x000000, if g.dark { 0.35 } else { 0.12 }), offset: point(px(0.), px(20.)), blur_radius: px(48.), spread_radius: px(0.) }])
        // The Christmas theme: snow lies on every pane of glass.
        .when(g.snowy, |d| d.child(super::winter::snow_cap(7)))
        // Stranger Things: roots of the other side lie on every pane of glass.
        .when(g.upside, |d| d.child(super::upside::vines(7)))
}

/// A very soft spot of color: discs stacked, each softened by a blurred shadow.
fn blob(x: f32, y: f32, radius: f32, color: u32, alpha: f32) -> gpui::Div {
    const STEPS: usize = 9;
    let mut layer = div().absolute().left_0().top_0().size_full();
    for k in 0..STEPS {
        let r = radius * (1.0 - k as f32 / STEPS as f32 * 0.88);
        let a = alpha / STEPS as f32 * 1.6;
        layer = layer.child(
            div().absolute().left(px(x - r)).top(px(y - r)).size(px(r * 2.0)).rounded_full().bg(hex(color, a)).shadow(vec![BoxShadow {
                color: hex(color, a),
                offset: point(px(0.), px(0.)),
                blur_radius: px(r * 0.6),
                spread_radius: px(0.),
            }]),
        );
    }
    layer
}

/// What the wallpaper's image was drawn for: its name, dark or light, the base color, the window's size
/// (rounded: a window being resized draws it again every 32 points only).
#[derive(Clone, PartialEq)]
struct BackdropKey(String, bool, u32, u32, u32);

impl Shell {
    /// The wallpaper: the base color and its spots of color fading smoothly, computed as an image (half
    /// the window's size, stretched smoothly), with a little noise. Drawn as discs on top of each
    /// other (GPUI has no radial gradient), its fading showed steps, bands.
    fn backdrop_image(&mut self, name: &str, dark: bool, base: Hsla, w: f32, h: f32, window: &mut Window, cx: &mut Context<Self>) -> std::sync::Arc<gpui::RenderImage> {
        let rgb = base.to_rgb();
        let base_hex = ((rgb.r * 255.) as u32) << 16 | ((rgb.g * 255.) as u32) << 8 | (rgb.b * 255.) as u32;
        let key = BackdropKey(name.to_owned(), dark, base_hex, (w / 32.).ceil() as u32, (h / 32.).ceil() as u32);
        if let Some((k, image)) = &self.backdrop
            && *k == key
        {
            return image.clone();
        }
        let (iw, ih) = (key.3 as f32 * 32., key.4 as f32 * 32.);
        let image = match colors::obsidian_light(name) {
            Some(light) => obsidian::backdrop(light, iw, ih),
            None => std::sync::Arc::new(gpui::RenderImage::new([image::Frame::new({
                // The Christmas theme's winter night, drawn in it.
                let night = (name == colors::CHRISTMAS_WALLPAPER).then(|| christmas::Night::new(iw, ih));
                backdrop_pixels(&colors::wallpaper(name, dark), [rgb.r, rgb.g, rgb.b], iw, ih, night.as_ref())
            })])),
        };
        let relit = colors::obsidian_light(name).is_some() && self.backdrop.as_ref().is_some_and(|(k, _)| k.0 != name && colors::obsidian_light(&k.0).is_some());
        if let Some((_, old)) = self.backdrop.replace((key, image.clone())) {
            let gone = if relit { self.backdrop_was.replace((old, Instant::now())).map(|(i, _)| i) } else { Some(old) };
            if let Some(gone) = gone {
                cx.drop_image(gone, Some(window));
            }
        }
        image
    }
}

/// The wallpaper's pixels (BGRA, as GPUI draws them), for a window of `w` × `h` points.
fn backdrop_pixels(spots: &[colors::Spot], base: [f32; 3], w: f32, h: f32, night: Option<&christmas::Night>) -> image::RgbaImage {
    const SCALE: f32 = 0.5;
    let (iw, ih) = ((w * SCALE).max(1.) as u32, (h * SCALE).max(1.) as u32);
    let mut out = image::RgbaImage::new(iw, ih);
    for (px_, py_, pixel) in out.enumerate_pixels_mut() {
        let (x, y) = ((px_ as f32 + 0.5) / SCALE, (py_ as f32 + 0.5) / SCALE);
        let mut c = base;
        for s in spots {
            let (dx, dy) = (x - w * s.x, y - h * s.y);
            let d = (dx * dx + dy * dy).sqrt() / s.radius;
            // Strongest in the middle, gone a little past the radius: as the discs did.
            let a = (s.alpha * 1.35 * (-(d * d) * 0.9).exp()).min(0.95);
            let [r, g, b] = [(s.color >> 16) & 0xff, (s.color >> 8) & 0xff, s.color & 0xff].map(|v| v as f32 / 255.);
            c = [c[0] + (r - c[0]) * a, c[1] + (g - c[1]) * a, c[2] + (b - c[2]) * a];
        }
        if let Some(night) = night {
            night.paint(x, y, &mut c);
        }
        // A little noise (under one step of 256): no step between two shades shows.
        let n = (px_.wrapping_mul(1_973) ^ py_.wrapping_mul(9_277) ^ 0x5bd1e995).wrapping_mul(0x2c1b_3c6d);
        let noise = ((n >> 16) & 0xff) as f32 / 255. - 0.5;
        let q = |v: f32| (v * 255. + noise).round().clamp(0., 255.) as u8;
        *pixel = image::Rgba([q(c[2]), q(c[1]), q(c[0]), 255]);
    }
    out
}

/// A panel of the header; under Obsidienne, nothing: what it holds sits on the background.
fn bare_panel(g: &Glass) -> gpui::Div {
    if g.obsidian { div() } else { glass_panel(g) }
}

fn pill(text: impl Into<SharedString>, fg: Hsla, bg: Hsla, edge: Hsla) -> gpui::Div {
    div().px(px(12.)).py(px(5.)).rounded_full().bg(bg).border_1().border_color(edge).text_size(px(12.)).text_color(fg).whitespace_nowrap().child(text.into())
}

/// A gauge of the header: its label over its value, as wide as its longest value (« 100 % »,
/// « 128,0 Go »), so the bar doesn't move as the numbers change.
fn stat(label: &'static str, value: String, g: &Glass) -> gpui::Div {
    // The mono font's characters: 0.6 of its size.
    let widest = if value.ends_with('%') { "100 %".len() } else { "128,0 Go".len() };
    div().flex().flex_col().child(div().text_size(px(10.)).text_color(g.muted).child(label)).child(div().min_w(px(widest as f32 * 12. * 0.6)).font_family(super::pane::mono_font()).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(value))
}

/// A load as a color, warmer near the limit: none (the text's own) under 70 %, then yellow, orange
/// from 80 %, red from 90 %.
fn heat(percent: f64) -> Option<Hsla> {
    match percent {
        p if p >= 90. => Some(colors::danger()),
        p if p >= 80. => Some(gpui::hsla(28. / 360., 0.95, 0.62, 1.)),
        p if p >= 70. => Some(gpui::hsla(45. / 360., 0.95, 0.62, 1.)),
        _ => None,
    }
}

/// A gauge of the header: its value colored by `heat`.
fn hot_stat(label: &'static str, value: String, percent: f64, g: &Glass) -> gpui::Div {
    if g.obsidian {
        return obsidian::gauge(label, value, percent, heat(percent).filter(|_| percent >= 90.));
    }
    stat(label, value, g).when_some(heat(percent), |d, c| d.text_color(c))
}

/// The details of the header's gauges, shown while the pointer is over them: the last minute of
/// the CPU and the GPU, the memory, each disk.
fn resources_card(snap: &crate::sysmon::Snapshot, t: &'static crate::i18n::Strings, g: &Glass) -> gpui::Div {
    let accent = g.accent;
    let color = |p: f64| heat(p).unwrap_or(accent);
    let pct = |v: f64| format!("{v:.0} %");
    let head = |label: &str, value: String, p: f64| {
        div().flex().items_center().gap(px(8.)).child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(g.text).child(label.to_owned())).child(div().flex_none().whitespace_nowrap().font_family(super::pane::mono_font()).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(heat(p).unwrap_or(g.text)).child(value))
    };
    let note = |s: String| div().text_size(px(11.)).text_color(g.muted).child(s);
    let bar = |f: f64, c: Hsla| div().w_full().h(px(6.)).rounded(px(3.)).bg(g.hover).child(div().h_full().rounded(px(3.)).bg(c).w(gpui::relative(f.clamp(0., 1.) as f32)));
    // The last minute, a thin bar a second, its height the load.
    let curve = |samples: &std::collections::VecDeque<f32>| {
        let pad = crate::sysmon::HISTORY.saturating_sub(samples.len());
        div().h(px(34.)).w_full().flex().items_end().gap(px(1.)).rounded(px(6.)).bg(g.hover).px(px(3.)).pt(px(3.)).children((0..pad).map(|_| div().flex_1().h(px(1.)))).children(samples.iter().map(|&v| {
            div().flex_1().h(gpui::relative((v / 100.).clamp(0.03, 1.))).rounded_t(px(1.5)).bg(with_alpha_hsla(color(v as f64), 0.85))
        }))
    };
    let stats = |samples: &std::collections::VecDeque<f32>| {
        let avg = if samples.is_empty() { 0. } else { samples.iter().sum::<f32>() as f64 / samples.len() as f64 };
        let max = samples.iter().copied().fold(0.0_f32, f32::max) as f64;
        t.resources_stats.replace("{avg}", &pct(avg)).replace("{max}", &pct(max))
    };
    let section = || div().flex().flex_col().gap(px(6.));
    let mut card = glass_panel(g)
        .w(px(330.))
        .p(px(16.))
        .rounded(px(18.))
        .bg(with_alpha_hsla(g.panel, 0.97))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(div().text_size(px(14.)).font_weight(FontWeight::BOLD).text_color(g.text).child(t.resources_title));
    let cpu = snap.cpu.back().copied().unwrap_or(0.) as f64;
    card = card.child(section().child(head("CPU", pct(cpu), recent(&snap.cpu))).child(curve(&snap.cpu)).child(note(stats(&snap.cpu))));
    if snap.gpu_known {
        let gpu = snap.gpu.back().copied().unwrap_or(0.) as f64;
        card = card.child(section().child(head("GPU", pct(gpu), recent(&snap.gpu))).child(curve(&snap.gpu)).child(note(stats(&snap.gpu))));
    }
    if snap.ram_total > 0 {
        let p = snap.ram_used as f64 / snap.ram_total as f64 * 100.;
        card = card.child(section().child(head("RAM", format!("{} / {}", size_label(snap.ram_used), size_label(snap.ram_total)), p)).child(bar(p / 100., color(p))).child(note(format!("{} · {}", pct(p), t.resources_free.replace("{n}", &size_label(snap.ram_total.saturating_sub(snap.ram_used)))))));
    }
    for d in &snap.disks {
        let p = if d.total == 0 { 0. } else { d.used as f64 / d.total as f64 * 100. };
        // A Mac's volume by its name alone, its folder says nothing more.
        let name = d.mount.strip_prefix("/Volumes/").unwrap_or(&d.mount);
        card = card.child(section().child(head(&format!("{} {name}", t.procs_col_disk), format!("{} / {}", size_label(d.used), size_label(d.total)), p)).child(bar(p / 100., color(p))).child(note(format!("{} · {}", pct(p), t.resources_free.replace("{n}", &size_label(d.total.saturating_sub(d.used))))))); 
    }
    card.child(div().text_size(px(11.)).text_color(with_alpha_hsla(g.muted, 0.8)).child(t.resources_click))
}

/// The latest samples' mean (a load's color steady through its brief peaks).
fn recent(samples: &std::collections::VecDeque<f32>) -> f64 {
    let last: Vec<f32> = samples.iter().rev().take(5).copied().collect();
    if last.is_empty() { 0. } else { last.iter().sum::<f32>() as f64 / last.len() as f64 }
}

/// The cwd shown in the header: the home folder as `~`.
fn tidy_path(path: &std::path::Path) -> String {
    let text = path.display().to_string();
    match directories::BaseDirs::new().map(|d| d.home_dir().display().to_string()) {
        Some(home) if text.starts_with(&home) => format!("~{}", &text[home.len()..]),
        _ => text,
    }
}

fn size_label(bytes: u64) -> String {
    format!("{:.1} Go", bytes as f64 / 1_073_741_824.0).replace('.', ",")
}

impl Shell {
    fn header_h(&self) -> f32 {
        if self.pile_theme() { 104. } else { HEADER_H }
    }

    fn header(&self, g: &Glass, maximized: bool, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tabs.get(self.active);
        let page = self.page.map(|p| match p {
            Page::Notes => {
                let t = self.config.settings.language.strings();
                let n = &cx.global::<Shared>().notes;
                (t.notes.to_owned(), n.place_name(n.place, t))
            }
            Page::Procs => {
                let t = self.config.settings.language.strings();
                (t.procs_tool.to_owned(), String::new())
            }
            Page::Disk => {
                let t = self.config.settings.language.strings();
                (t.disk_title.to_owned(), String::new())
            }
            Page::Notifs => {
                let t = self.config.settings.language.strings();
                (t.notices_title.to_owned(), String::new())
            }
            Page::Servers => {
                let t = self.config.settings.language.strings();
                (t.srv_title.to_owned(), String::new())
            }
            Page::Dev => {
                let t = self.config.settings.language.strings();
                let sub = match self.dev_tool() {
                    devpage::DevTool::Node => "Node.js",
                    devpage::DevTool::Mail => t.mail_tool,
                    tool => tool.env().map_or("", crate::envs::Kind::name),
                };
                (t.cat_dev.to_owned(), sub.to_owned())
            }
            Page::Projects => {
                let t = self.config.settings.language.strings();
                let sub = self.proj_ui.as_ref().and_then(|u| u.selected).and_then(|id| self.config.projects.iter().find(|p| p.id == id)).map(|p| p.name.clone()).unwrap_or_default();
                (t.cat_projects.to_owned(), sub)
            }
            Page::Music => {
                let t = self.config.settings.language.strings();
                let m = &cx.global::<Shared>().music;
                let sub = m.player.current.as_ref().map(|s| format!("♪ {} — {}", s.title, s.artist)).unwrap_or_default();
                (t.music_nav.to_owned(), sub)
            }
            Page::Track => {
                let t = self.config.settings.language.strings();
                let sub = self.config.settings.track_selected.as_ref().and_then(|id| cx.global::<Shared>().track.projects.get(id)).map(|p| p.client.as_ref().map_or(p.name.clone(), |c| format!("{c} · {}", p.name))).unwrap_or_default();
                (t.cat_track.to_owned(), sub)
            }
        });
        let title = match &page {
            Some((title, _)) => title.clone(),
            None => tab.map(|t| t.title(cx)).unwrap_or_default(),
        };
        let cwd = match page {
            Some((_, sub)) => sub,
            None => tab.and_then(|t| t.panes.get(&t.focused)).and_then(|p| p.read(cx).term.cwd()).map(|p| tidy_path(&p)).unwrap_or_default(),
        };
        let snap = cx.global::<Shared>().sysmon.snapshot();
        let cpu = snap.cpu.back().copied().unwrap_or(0.0);
        let unread = self.unread();
        // The machine's load, unless turned off (Settings › Appearance).
        let resources = self.config.settings.resources_panel;
        let mut capsule = bare_panel(g).when(g.snowy, |d| d.child(super::winter::icicles())).when(g.upside, |d| d.child(super::upside::bulbs(1))).h(px(44.)).when(!g.obsidian, |d| d.rounded_full()).flex().items_center().gap(px(14.)).pl(px(if resources { 16. } else { 6. })).pr(px(6.)).when(resources, |d| d.child(
            div()
                .id("header-load")
                .flex()
                .items_center()
                .gap(px(if g.obsidian { 22. } else { 14. }))
                .cursor_pointer()
                .rounded(px(8.))
                .hover(|s| s.opacity(0.8))
                .on_hover(cx.listener(|this, on: &bool, _, cx| {
                    this.load_hover.0 = *on;
                    cx.notify();
                }))
                .on_click(cx.listener(|this, _: &gpui::ClickEvent, window, cx| this.open_procs(window, cx)))
                .child(hot_stat("CPU", format!("{cpu:.0} %"), recent(&snap.cpu), g))
                .when(snap.gpu_known, |d| d.child(hot_stat("GPU", format!("{:.0} %", snap.gpu.back().copied().unwrap_or(0.0)), recent(&snap.gpu), g)))
                .child(hot_stat("RAM", size_label(snap.ram_used), if snap.ram_total == 0 { 0. } else { snap.ram_used as f64 / snap.ram_total as f64 * 100. }, g)),
        ));
        // The fullest disk; each one under the pointer.
        let ratio = |d: &crate::sysmon::DiskInfo| if d.total == 0 { 0. } else { d.used as f64 / d.total as f64 * 100. };
        if let Some(fullest) = snap.disks.iter().map(ratio).reduce(f64::max).filter(|_| resources) {
            let t = self.config.settings.language.strings();
            let disk = hot_stat(t.resources_disk, format!("{fullest:.0} %"), fullest, g);
            capsule = capsule.child(
                div()
                    .id("header-disk")
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.8))
                    .on_hover(cx.listener(|this, on: &bool, _, cx| {
                        this.load_hover.1 = *on;
                        cx.notify();
                    }))
                    .on_click(cx.listener(|this, _: &gpui::ClickEvent, window, cx| this.open_disk(window, cx)))
                    .child(disk),
            );
        }
        if resources && (self.load_hover.0 || self.load_hover.1) {
            let t = self.config.settings.language.strings();
            capsule = capsule.relative().child(gpui::deferred(div().absolute().top(px(52.)).right(px(0.)).child(resources_card(&snap, t, g))).with_priority(1));
        }
        let bell = div()
            .id("bell")
            .relative()
            .size(px(34.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(self.notifs_open, |d| d.bg(g.picked))
            .hover(|s| s.bg(g.hover))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    // Just closed by this very click (outside the panel): not opened again.
                    if this.notifs_closed.take().is_some_and(|at| at.elapsed() < Duration::from_millis(100)) {
                        return;
                    }
                    this.notifs_open = !this.notifs_open;
                    if this.notifs_open {
                        this.see_all_notices();
                    }
                    cx.notify();
                }),
            )
            .child(super::icons::icon("bell", 17., g.text))
            .when(unread > 0, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(1.))
                        .right(px(0.))
                        .size(px(16.))
                        .rounded_full()
                        .bg(g.accent)
                        .text_color(g.on_accent)
                        .text_size(px(10.))
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(unread.to_string()),
                )
            });
        let gear = div()
            .id("gear")
            .size(px(34.))
            .rounded_full()
            .bg(if self.settings_page.is_some() { g.accent } else if g.obsidian { gpui::transparent_black() } else { g.hover })
            .hover(|s| if g.obsidian && self.settings_page.is_none() { s.bg(g.hover) } else { s })
            .when(self.settings_page.is_some(), |d| d.text_color(g.on_accent))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if !std::mem::take(&mut this.settings_closed_by_press) {
                    this.open_settings(None, cx);
                }
            }))
            .child(super::icons::icon("settings", 17., if self.settings_page.is_some() { g.on_accent } else { g.text }));
        capsule = capsule.child(bell).child(gear);
        let t = self.config.settings.language.strings();
        let mut claude = Some(self.assistant_button(cx).into_any_element()).filter(|_| self.claude_installed);
        let mut dock = Some(self.dock(g, cx).into_any_element());
        let mut search = Some(
            if g.obsidian { obsidian::sunk() } else { glass_panel(g) }
                .when(g.snowy, |d| d.child(super::winter::icicles()))
                .when(g.upside, |d| d.child(super::upside::bulbs(2)))
                .id("palette-button")
                .cursor_pointer()
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_palette(window, cx)))
                .h(px(44.))
                .flex_none()
                .when(!g.obsidian, |d| d.rounded_full())
                .flex()
                .items_center()
                .gap(px(10.))
                .pl(px(16.))
                .pr(px(18.))
                .text_color(g.muted)
                .tooltip(tree::tooltip(t.palette_hint))
                .child(super::icons::icon("search", 16., g.muted))
                .child(div().whitespace_nowrap().child(t.editor_find))
                .when(g.obsidian, |d| d.child(div().pl(px(10.)).text_size(px(12.)).whitespace_nowrap().child(config::Shortcut::command('K').label())))
                .into_any_element(),
        );
        // (Obsidienne: on a row of its own.)
        let (mut status, state) = if g.obsidian { (None, Some(capsule.into_any_element())) } else { (Some(capsule.into_any_element()), None) };
        // Each block dragged onto another takes its place.
        let accent = g.accent;
        let parts: Vec<AnyElement> = config::HeaderPart::ordered(&self.config.settings.header_order)
            .into_iter()
            .filter_map(|part| {
                let (element, label) = match part {
                    config::HeaderPart::Claude => (claude.take()?, "Claude"),
                    config::HeaderPart::Dock => (dock.take()?, t.header_dock),
                    config::HeaderPart::Search => (search.take()?, t.editor_find),
                    config::HeaderPart::Status => (status.take()?, t.header_status),
                };
                Some(
                    div()
                        .id(SharedString::from(format!("header-{part:?}")))
                        .flex_none()
                        .rounded_full()
                        .occlude()
                        .capture_any_mouse_down(self.settings_closer(cx))
                        .on_drag(HeaderDrag(part, label), |d, _, _, cx| cx.new(|_| islanddrag::DragChip::new(d.1.into(), 1)))
                        .drag_over::<HeaderDrag>(move |s, d, _, _| if d.0 != part { s.shadow(vec![BoxShadow { color: accent, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(3.) }]) } else { s })
                        .on_drop(cx.listener(move |this, d: &HeaderDrag, _, cx| {
                            let order = config::HeaderPart::moved(&this.config.settings.header_order, d.0, part);
                            if order != config::HeaderPart::ordered(&this.config.settings.header_order) {
                                this.config.settings.header_order = order;
                                this.share_config(cx);
                                cx.notify();
                            }
                        }))
                        .child(element)
                        .into_any_element(),
                )
            })
            .collect();
        // Obsidienne: two rows, the machine's state over the tab's name in wide letters.
        if g.obsidian {
            return div()
                .id("header")
                .map(|d| self.window_drag(d))
                .h(px(self.header_h()))
                .flex_none()
                .flex()
                .flex_col()
                .justify_between()
                .px(px(6.))
                .child(
                    div()
                        .h(px(44.))
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .child(div().flex_1().min_w_0().font_family(super::pane::mono_font()).text_size(px(12.5)).text_color(stone(0xc3bdd0)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(cwd))
                        .children(state)
                        .children(self.window_buttons(maximized, cx)),
                )
                .child(
                    div()
                        .h(px(54.))
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .child(div().flex_1().min_w_0().font_family(obsidian::WIDE).text_size(px(if narrow { 28. } else { 44. })).line_height(px(54.)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(title))
                        .children(self.stage_choice(g, cx))
                        .children(parts),
                );
        }
        div()
            .id("header")
            .map(|d| self.window_drag(d))
            .h(px(HEADER_H))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(6.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().text_size(px(13.)).text_color(g.muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(cwd))
                    .child(div().text_size(px(28.)).font_weight(FontWeight::EXTRA_BOLD).line_height(px(32.)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(title)),
            )
            .child(div().flex_1())
            .children(parts)
            // Windows: the window's buttons, last, out of the blocks reordered.
            .children(self.window_buttons(maximized, cx))
    }

    /// The panes of the tab shown, split as in its layout.
    fn panes(&mut self, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.tabs.get_mut(self.active) else { return div().into_any_element() };
        let zoomed = tab.zoomed_pane();
        if g.obsidian {
            return self.stage(g, window, cx);
        }
        if let Some(z) = zoomed {
            return self.pane_card(z, g, window, cx).into_any_element();
        }
        self.grid(g, window, cx)
    }

    /// The panes side by side.
    fn grid(&mut self, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let layout = self.tabs[self.active].layout.clone_shape();
        let several = layout.leaves().len() > 1;
        let tree = self.node(&layout, g, window, cx);
        if !several {
            return tree;
        }
        // A pane dragged by its bar: dropped in the middle of another, they swap places; near one of its
        // edges, it goes on that side of it; near an edge of the whole tab, on that side of all the
        // others. Where it would go lights up.
        let bounds = self.panes_bounds.clone();
        let shown = self.pane_drop.filter(|_| cx.has_active_drag()).and_then(|(dragged, drop)| {
            let all = self.panes_bounds.get()?;
            let (layout, rects) = self.drop_rects();
            let area = drop.area(layout, &rects);
            let from = rects.iter().find(|(id, _)| *id == dragged).map(|(_, r)| *r);
            Some((all, area, from, matches!(drop, crate::pane::PaneDrop::Swap(_))))
        });
        let mut out = div()
            .relative()
            .size_full()
            .flex()
            .child(tree)
            .child(gpui::canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {}).absolute().size_full())
            .on_drag_move::<PaneDrag>(cx.listener(|this, ev: &gpui::DragMoveEvent<PaneDrag>, _, cx| {
                let dragged = ev.drag(cx).0;
                let p = ev.event.position;
                let (layout, rects) = this.drop_rects();
                let drop = crate::pane::drop_at((f32::from(p.x), f32::from(p.y)), dragged, layout, &rects).map(|d| (dragged, d));
                if drop != this.pane_drop {
                    this.pane_drop = drop;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|this, d: &PaneDrag, window, cx| {
                let drop = this.pane_drop.take().filter(|(dragged, _)| *dragged == d.0);
                let Some((dragged, drop)) = drop else {
                    cx.notify();
                    return;
                };
                let Some(tab) = this.tabs.get_mut(this.active) else { return };
                let moved = match drop {
                    crate::pane::PaneDrop::Swap(target) => {
                        tab.layout.swap(dragged, target);
                        true
                    }
                    crate::pane::PaneDrop::Beside(target, side) => tab.layout.move_to(dragged, target, side),
                };
                if moved {
                    tab.focused = dragged;
                    this.focus_pane(window, cx);
                }
                cx.notify();
            }));
        if let Some((all, area, from, swap)) = shown {
            let at = |r: crate::pane::Sides| {
                div().absolute().left(px(r.left - f32::from(all.origin.x))).top(px(r.top - f32::from(all.origin.y))).w(px(r.right - r.left)).h(px(r.bottom - r.top))
            };
            if let Some(from) = from {
                out = out.child(at(from).rounded(px(22.)).bg(hex(0x000000, 0.25)));
            }
            out = out.child(
                at(area)
                    .p(px(3.))
                    .child(
                        div()
                            .size_full()
                            .rounded(px(18.))
                            .bg(with_alpha_hsla(g.accent, 0.2))
                            .border_2()
                            .border_color(g.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(swap, |d| d.child(div().text_size(px(42.)).text_color(g.accent).child("⇄"))),
                    ),
            );
        }
        out.into_any_element()
    }

    /// The panes of the tab shown and all of them together, on screen, for a pane being dragged.
    fn drop_rects(&self) -> (crate::pane::Sides, Vec<(PaneId, crate::pane::Sides)>) {
        let sides = |b: &gpui::Bounds<gpui::Pixels>| crate::pane::Sides {
            left: f32::from(b.origin.x),
            top: f32::from(b.origin.y),
            right: f32::from(b.origin.x + b.size.width),
            bottom: f32::from(b.origin.y + b.size.height),
        };
        let Some(tab) = self.tabs.get(self.active) else { return (crate::pane::Sides { left: 0., top: 0., right: 0., bottom: 0. }, Vec::new()) };
        let bounds = self.pane_bounds.borrow();
        let rects = tab.layout.leaves().into_iter().filter_map(|id| bounds.get(&id).map(|b| (id, sides(b)))).collect();
        let all = self.panes_bounds.get().map(|b| sides(&b)).unwrap_or(crate::pane::Sides { left: 0., top: 0., right: 0., bottom: 0. });
        (all, rects)
    }

    fn node(&self, node: &Node, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match node {
            Node::Leaf(id) => self.pane_card(*id, g, window, cx).into_any_element(),
            Node::Split { axis, ratio, a, b } => {
                let key = b.first_leaf();
                let axis = *axis;
                let horizontal = axis == Axis::Horizontal;
                let first = self.node(a, g, window, cx);
                let second = self.node(b, g, window, cx);
                let bounds = self.split_bounds.clone();
                let divider = div()
                    .id(("divider", key as usize))
                    .flex_none()
                    .when(horizontal, |d| d.w(px(GAP)).h_full().cursor(CursorStyle::ResizeLeftRight))
                    .when(!horizontal, |d| d.h(px(GAP)).w_full().cursor(CursorStyle::ResizeUpDown))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if let Some(b) = this.split_bounds.borrow().get(&key) {
                                let (start, total) = if horizontal { (f32::from(b.origin.x), f32::from(b.size.width)) } else { (f32::from(b.origin.y), f32::from(b.size.height)) };
                                this.divider = Some(DividerDrag { key, axis, start, total });
                            }
                            cx.stop_propagation();
                        }),
                    );
                let container = div().flex().size_full().min_w_0().min_h_0().when(!horizontal, |d| d.flex_col());
                // However small its share, each part keeps its panes' bars in view.
                let part = |el: AnyElement, share: f32, min_h: f32| {
                    div().flex_basis(relative(share)).flex_grow().flex_shrink().min_w_0().min_h(px(min_h)).flex().child(el)
                };
                container
                    .child(part(first, *ratio, min_height(a)))
                    .child(divider)
                    .child(part(second, 1.0 - *ratio, min_height(b)))
                    .child(
                        gpui::canvas(
                            move |b, _, _| {
                                bounds.borrow_mut().insert(key, b);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .relative()
                    .into_any_element()
            }
        }
    }

    fn pane_card(&self, id: PaneId, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tab = &self.tabs[self.active];
        let focused = tab.focused == id;
        let pane = tab.panes.get(&id).cloned();
        let in_front = pane.as_ref().is_some_and(|p| p.read(cx).focus.is_focused(window));
        let card = div()
            .id(("pane", id as usize))
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .rounded(px(if g.obsidian { slabs::RADIUS } else { 22. }))
            .bg(if focused { g.pane_focused } else { g.pane })
            .border_1()
            .border_color(g.edge)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if let Some(tab) = this.tabs.get_mut(this.active)
                        && tab.focused != id
                    {
                        tab.focused = id;
                        cx.notify();
                    }
                }),
            )
            // A right click in the terminal: the pane's menu (copy, paste, split…), as on its bar.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    if let Some(tab) = this.tabs.get_mut(this.active) {
                        tab.focused = id;
                    }
                    this.open_pane_menu(id, ev.position, cx);
                    cx.stop_propagation();
                }),
            );
        let card = if focused {
            card.border_color(with_alpha_hsla(g.accent, if in_front { 0.9 } else { 0.45 })).when(!g.obsidian, |d| d.shadow(vec![
                BoxShadow { color: with_alpha_hsla(g.accent, 0.28), offset: point(px(0.), px(0.)), blur_radius: px(50.), spread_radius: px(0.) },
                BoxShadow { color: hex(0x000000, 0.35), offset: point(px(0.), px(24.)), blur_radius: px(50.), spread_radius: px(0.) },
            ]))
        } else {
            card
        };
        // Obsidienne: stone, lighter at the top, lit along its edge.
        let card = if g.obsidian {
            let stop = gpui::linear_color_stop;
            let rim = if focused { 0.35 } else { 0. };
            card.bg(gpui::linear_gradient(180., stop(stone(0x1a1721), 0.), stop(stone(0x131118), 1.)))
                .border_color(obsidian::mix(hex(0xffffff, 0.09), with_alpha_hsla(g.accent, 0.6), rim))
                .child(div().absolute().top_0().left_0().right_0().h(px(46.)).bg(gpui::linear_gradient(180., stop(stone(0x2b2734), 0.), stop(stone(0x1a1721), 1.))))
                .child(div().absolute().top_0().left(px(4.)).right(px(4.)).h(px(1.)).bg(with_alpha_hsla(obsidian::mix(g.accent, gpui::white(), 0.12), if focused { 0.95 } else { 0.55 })))
        } else {
            card
        };
        let bounds = self.pane_bounds.clone();
        let card = card
            // The Christmas theme: frost in the glass's corners; Stranger Things: the growth. Behind the
            // bar and the text.
            .when(g.snowy, |d| d.child(super::winter::frost()))
            .when(g.upside, |d| d.child(super::upside::corners()))
            .child(self.pane_bar(id, focused, window, cx))
            .child(div().flex_1().min_h_0().children(pane))
            // A live theme: what piles up on it while nothing is typed.
            .children(self.live_drift())
            .child(gpui::canvas(move |b, _, _| {
                bounds.borrow_mut().insert(id, b);
            }, |_, _, _, _| {}).absolute().top_0().left_0().size_full())
            .relative()
            .children(self.search_box(id, cx));
        if !g.snowy && !g.upside {
            return card.into_any_element();
        }
        // And snow or roots lying on its top edge, out of the card (which clips what it holds).
        div()
            .relative()
            .flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .child(card)
            .when(g.snowy, |d| d.child(super::winter::snow_cap(id as u32)))
            .when(g.upside, |d| d.child(super::upside::vines(id as u32)))
            .into_any_element()
    }

    /// The dock, in the header left of the search: the terminals and the pages shown in their place.
    fn dock(&self, g: &Glass, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.page;
        // The categories turned off in Settings › Appearance leave the dock.
        let hidden = self.config.settings.hidden_categories.clone();
        let shown = move |c: config::Category| !hidden.contains(&c);
        let t = self.config.settings.language.strings();
        let item = |id: &'static str, glyph: &'static str, tip: &'static str, active: bool| {
            let opens = match id {
                "d-dev" => Some(Page::Dev),
                "d-php" => Some(Page::Projects),
                "d-notes" => Some(Page::Notes),
                "d-suivi" => Some(Page::Track),
                "d-music" => Some(Page::Music),
                _ => None,
            };
            // A right click: in a new window.
            let b = div()
                .id(id)
                .size(px(34.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .tooltip(tree::tooltip(tip))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        let t = this.config.settings.language.strings();
                        this.menu = Some(panebar::Menu::new(ev.position, vec![panebar::Entry::item_owned(t.new_window_open.into(), panebar::PaneAction::PageNewWindow(opens))]));
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(super::icons::icon(glyph, 17., if !active { g.text } else if g.obsidian { obsidian::on_pick(g) } else { g.on_accent }));
            if active && g.obsidian {
                obsidian::pick(b.relative().rounded(px(8.)), g)
            } else if active {
                b.bg(g.accent).text_color(g.on_accent).shadow(vec![BoxShadow { color: with_alpha_hsla(g.accent, 0.45), offset: point(px(0.), px(4.)), blur_radius: px(14.), spread_radius: px(0.) }])
            } else {
                b.text_color(g.text).hover(|s| s.bg(g.hover))
            }
        };
        bare_panel(g)
            .when(g.snowy, |d| d.child(super::winter::icicles()))
            .when(g.upside, |d| d.child(super::upside::bulbs(3)))
            .h(px(44.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .when(!g.obsidian, |d| d.px(px(5.)).rounded_full())
            .child(item("d-term", "terminal", t.ws_terminals, page.is_none()).on_click(cx.listener(|this, _: &gpui::ClickEvent, window, cx| this.close_page(window, cx))))
            .when(shown(config::Category::Dev), |d| d.child(item("d-dev", "code", t.cat_dev, page == Some(Page::Dev)).on_click(cx.listener(|this, _: &gpui::ClickEvent, window, cx| this.open_dev(None, window, cx)))))
            .when(shown(config::Category::Projects), |d| d.child(item("d-php", "php", t.cat_projects, page == Some(Page::Projects)).on_click(cx.listener(|this, _: &gpui::ClickEvent, window, cx| this.open_projects(None, window, cx)))))
            .when(shown(config::Category::Notes), |d| d.child(item("d-notes", "pencil", t.notes, page == Some(Page::Notes)).on_click(cx.listener(|this, _: &gpui::ClickEvent, window, cx| this.open_notes(window, cx)))))
            .when(shown(config::Category::Track), |d| d.child(item("d-suivi", "clock", t.cat_track, page == Some(Page::Track)).on_click(cx.listener(|this, _: &gpui::ClickEvent, window, cx| this.open_track(window, cx)))))
            .when(shown(config::Category::Music), |d| d.child(item("d-music", "music", t.music_nav, page == Some(Page::Music)).on_click(cx.listener(|this, _: &gpui::ClickEvent, window, cx| this.open_music(None, window, cx)))))
    }

    fn on_divider_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.global_mut::<Shared>().recap.input = Instant::now();
        // Released where the window didn't see it.
        if ev.pressed_button != Some(MouseButton::Left) {
            self.end_drags(cx);
            return;
        }
        if self.git_drag_move(ev, cx) || self.files_drag_move(ev, cx) || self.island_drag_move(ev, cx) {
            return;
        }
        let Some(drag) = self.divider else { return };
        let pos = if drag.axis == Axis::Horizontal { f32::from(ev.position.x) } else { f32::from(ev.position.y) };
        let mut ratio = ((pos - drag.start) / drag.total).clamp(0.1, 0.9);
        if let Some(tab) = self.tabs.get_mut(self.active) {
            // Stacked: stopped where a pane's bar would be cut, as drawn (see `min_height`).
            if drag.axis == Axis::Vertical
                && let Some((a, b)) = split_min_heights(&tab.layout, drag.key)
                && drag.total > a + b + GAP
            {
                ratio = ratio.clamp(a / drag.total, 1.0 - (b + GAP) / drag.total);
            }
            set_ratio(&mut tab.layout, drag.key, ratio);
            cx.notify();
        }
    }
}

impl Shell {
    /// The pointer while a divider or a bar is dragged, kept wherever it goes.
    fn drag_cursor(&self) -> Option<CursorStyle> {
        if let Some(drag) = self.divider {
            return Some(if drag.axis == Axis::Horizontal { CursorStyle::ResizeLeftRight } else { CursorStyle::ResizeUpDown });
        }
        if self.island_drag.is_some() {
            return Some(CursorStyle::ResizeColumn);
        }
        self.git_drag_cursor().or_else(|| self.files_drag_cursor())
    }

    /// The dividers and bars dragged, let go.
    fn end_drags(&mut self, cx: &mut Context<Self>) {
        if self.drag_cursor().is_none() {
            return;
        }
        self.divider = None;
        self.git_drag = None;
        self.island_drag = None;
        self.files_drag_end();
        cx.notify();
    }

    /// The island's width, as dragged (kept in the settings).
    fn island_w(&self) -> f32 {
        self.config.settings.island_width.clamp(ISLAND_MIN, ISLAND_MAX)
    }

    /// The island's right edge, in the gap beside it: dragged to make it wider or narrower,
    /// double-clicked to give it back its width of origin.
    fn island_grip(&self, g: &crate::ui::colors::Glass, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.island_drag.is_some();
        div()
            .id("island-grip")
            .absolute()
            .top(px(24.))
            .bottom(px(24.))
            .right(px(-GAP + 4.))
            .w(px(GAP - 8.))
            .rounded_full()
            .cursor_col_resize()
            .when(on, |d| d.bg(with_alpha_hsla(g.accent, 0.5)))
            .hover(|s| s.bg(with_alpha_hsla(g.accent, 0.5)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if ev.click_count >= 2 {
                        this.island_drag = None;
                        this.config.settings.island_width = crate::config::default_island_width();
                    } else {
                        this.island_drag = Some((f32::from(ev.position.x), width));
                    }
                    cx.notify();
                }),
            )
    }

    fn island_drag_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        let Some((x, from)) = self.island_drag else { return false };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.island_drag = None;
            return false;
        }
        self.config.settings.island_width = (from + f32::from(ev.position.x) - x).clamp(ISLAND_MIN, ISLAND_MAX).round();
        cx.notify();
        true
    }
}

fn with_alpha_hsla(c: Hsla, alpha: f32) -> Hsla {
    Hsla { a: alpha, ..c }
}

/// The least height a part of a tab takes: each pane stacked in it with its bar whole.
fn min_height(node: &Node) -> f32 {
    match node {
        Node::Leaf(_) => PANE_MIN_H,
        Node::Split { axis: Axis::Vertical, a, b, .. } => min_height(a) + GAP + min_height(b),
        Node::Split { a, b, .. } => min_height(a).max(min_height(b)),
    }
}

/// The least heights of the two parts of the split whose second half starts with pane `key`.
fn split_min_heights(node: &Node, key: PaneId) -> Option<(f32, f32)> {
    match node {
        Node::Leaf(_) => None,
        Node::Split { a, b, .. } if b.first_leaf() == key => Some((min_height(a), min_height(b))),
        Node::Split { a, b, .. } => split_min_heights(a, key).or_else(|| split_min_heights(b, key)),
    }
}

/// The ratio of the split whose second half starts with pane `key`.
fn set_ratio(node: &mut Node, key: PaneId, value: f32) -> bool {
    match node {
        Node::Leaf(_) => false,
        Node::Split { ratio, a, b, .. } => {
            if b.first_leaf() == key {
                *ratio = value;
                return true;
            }
            set_ratio(a, key, value) || set_ratio(b, key, value)
        }
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.poll_files(window, cx);
        self.take_ssh_prompt(window, cx);
        self.ssh_claude_poll(window, cx);
        self.poll_uploads(cx);
        self.poll_db(window, cx);
        self.take_claude_notes(cx);
        self.recap_tick(window, cx);
        self.track_poll(window, cx);
        self.music_poll(cx);
        self.dev_poll(window, cx);
        self.projects_poll(window, cx);
        self.dictation_poll(cx);
        self.procs_poll();
        self.christmas_welcome();
        self.own_frame = cfg!(windows) || (cfg!(target_os = "linux") && matches!(window.window_decorations(), gpui::Decorations::Client { .. }));
        let mut look = cx.global::<Look>().clone();
        let mut light = look.glass.accent;
        if look.glass.obsidian {
            // The light of the tab shown, for everything drawn in this window (each view reads it there).
            look.glass.accent = colors::hsla(look.theme.accent);
            light = self.dawn(&look.glass, window);
            look.glass.accent = self.lit(look.glass).accent;
            if cx.global::<Look>().glass.accent != look.glass.accent {
                cx.global_mut::<Look>().glass.accent = look.glass.accent;
            }
        }
        let g = look.glass;
        // The window's place, kept for the next start.
        let (b, maximized, fullscreen) = match window.window_bounds() {
            gpui::WindowBounds::Windowed(b) => (b, false, false),
            gpui::WindowBounds::Maximized(b) => (b, true, false),
            gpui::WindowBounds::Fullscreen(b) => (b, false, true),
        };
        self.window_state = Some(config::WindowState { x: f32::from(b.origin.x), y: f32::from(b.origin.y), width: f32::from(b.size.width), height: f32::from(b.size.height), maximized, fullscreen });
        let vp = window.viewport_size();
        let (w, h) = (f32::from(vp.width), f32::from(vp.height));
        // Panes of other tabs keep answering their programs, but needn't redraw the window.
        let piled = self.piled();
        for (i, tab) in self.tabs.iter().enumerate() {
            for (id, pane) in &tab.panes {
                let visible = i == self.active && tab.zoomed.is_none_or(|(z, _)| z == *id) && (!piled || tab.focused == *id);
                pane.read(cx).term.set_visible(visible);
            }
        }

        let mut root = div()
            .id("shell")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(g.base)
            .font_family(crate::ui::ui_font())
            .text_size(px(14.))
            .text_color(g.text)
            .capture_key_down(cx.listener(Self::on_key))
            // The macOS menu bar's items (`ui::menubar`), for this window.
            .on_action(cx.listener(|this, _: &super::menubar::About, _, cx| this.open_settings(Some(settings::Page::About), cx)))
            .on_action(cx.listener(|this, _: &super::menubar::OpenSettings, _, cx| this.open_settings(Some(settings::Page::General), cx)))
            .on_action(cx.listener(|this, _: &super::menubar::Changelog, _, cx| this.open_settings(Some(settings::Page::Changelog), cx)))
            .on_action(cx.listener(|this, _: &super::menubar::Reload, window, cx| this.request_close(Closing::Restart, window, cx)))
            .on_action(cx.listener(|this, _: &super::menubar::Quit, window, cx| this.request_close(Closing::Quit, window, cx)))
            .on_action(cx.listener(|this, _: &super::menubar::NewWindow, _, cx| this.new_window(cx)))
            .on_action(cx.listener(|this, _: &super::pane::TextBigger, _, cx| this.text_by(1.0, cx)))
            .on_action(cx.listener(|this, _: &super::pane::TextSmaller, _, cx| this.text_by(-1.0, cx)))
            .capture_key_up(cx.listener(Self::on_key_up))
            // The dividers (panes, files, git) dragged: every move of the window's mouse, first of all
            // (no element above, nor where the pointer is, can keep it from them).
            .child({
                let shell = cx.entity().downgrade();
                let cursor = self.drag_cursor();
                gpui::canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        if let Some(cursor) = cursor {
                            window.set_window_cursor_style(cursor);
                        }
                        let shell = shell.clone();
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                            if phase == gpui::DispatchPhase::Capture {
                                let _ = shell.update(cx, |this, cx| this.on_divider_move(ev, window, cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_0()
            })
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_drags(cx)),
            );
        if self.splash_covers() {
            return root.children(self.splash_layer(window, cx)).children(self.window_lights(window, cx)).children(self.resize_edges(window, cx));
        }
        // A live theme paints its own scene in the wallpaper's place.
        if let Some(scene) = self.live_layer(window, cx) {
            root = root.child(scene);
        } else {
            let wallpaper = if g.obsidian { colors::obsidian_wallpaper(light) } else { look.wallpaper.clone() };
            let backdrop = self.backdrop_image(&wallpaper, g.dark, g.base, w, h, window, cx);
            let whole = |i| gpui::img(i).absolute().top_0().left_0().size_full().object_fit(gpui::ObjectFit::Fill);
            // From a light to another: the new one comes over the one before.
            let k = self.backdrop_was.as_ref().map(|(_, since)| since.elapsed().as_secs_f32() / 0.9);
            if let Some(k) = k.filter(|k| *k < 1.) {
                root = root.children(self.backdrop_was.as_ref().map(|(i, _)| whole(i.clone()))).child(whole(backdrop).opacity(k * k * (3. - 2. * k)));
                window.request_animation_frame();
            } else {
                if let Some((old, _)) = self.backdrop_was.take() {
                    cx.drop_image(old, Some(window));
                }
                root = root.child(whole(backdrop));
            }
        }
        // The Christmas theme's snow, behind the glass.
        root = root.children(self.christmas_back(w, h, window, cx));
        let island_w = self.island_w();
        let page_w = w - 2.0 * GAP - if self.island_shown { island_w + GAP } else { 0.0 };
        let panes = if self.assistant_wide() {
            // Claude's window takes this room, in glass: nothing under it to show through.
            div().into_any_element()
        } else if self.settings_page.is_some() {
            self.settings_view(window, cx)
        } else if self.page == Some(Page::Notes) {
            self.notes_view(&g, page_w, window, cx)
        } else if self.page == Some(Page::Procs) {
            let body = self.procs_view(&g, cx);
            glass_panel(&g).id("procs").size_full().rounded(px(20.)).overflow_hidden().when(g.snowy, |d| d.child(super::winter::frost())).when(g.upside, |d| d.child(super::upside::corners())).child(body).into_any_element()
        } else if self.page == Some(Page::Disk) {
            let body = self.disk_view(&g, cx);
            glass_panel(&g).id("disk").size_full().rounded(px(20.)).overflow_hidden().when(g.snowy, |d| d.child(super::winter::frost())).when(g.upside, |d| d.child(super::upside::corners())).child(body).into_any_element()
        } else if self.page == Some(Page::Servers) {
            let body = self.servers_view(&g, window, cx);
            bare_panel(&g).id("servers").size_full().rounded(px(20.)).overflow_hidden().when(g.snowy, |d| d.child(super::winter::frost())).when(g.upside, |d| d.child(super::upside::corners())).child(body).into_any_element()
        } else if self.page == Some(Page::Notifs) {
            let body = self.notifs_view(&g, cx);
            glass_panel(&g).id("notifs").size_full().rounded(px(20.)).overflow_hidden().when(g.snowy, |d| d.child(super::winter::frost())).when(g.upside, |d| d.child(super::upside::corners())).child(body).into_any_element()
        } else if self.page == Some(Page::Dev) {
            let body = self.dev_view(&g, window, cx);
            glass_panel(&g).id("dev").size_full().rounded(px(20.)).overflow_hidden().when(g.snowy, |d| d.child(super::winter::frost())).when(g.upside, |d| d.child(super::upside::corners())).child(body).into_any_element()
        } else if self.page == Some(Page::Projects) {
            let body = self.projects_view(&g, page_w, window, cx);
            glass_panel(&g).id("projects").size_full().rounded(px(20.)).overflow_hidden().when(g.snowy, |d| d.child(super::winter::frost())).when(g.upside, |d| d.child(super::upside::corners())).child(body).into_any_element()
        } else if self.page == Some(Page::Music) {
            let body = self.music_view(&g, page_w, window, cx);
            (if self.sleeve.on { bare_panel(&g) } else { glass_panel(&g) }).id("music").size_full().rounded(px(20.)).overflow_hidden().when(g.snowy, |d| d.child(super::winter::frost())).when(g.upside, |d| d.child(super::upside::corners())).child(body).into_any_element()
        } else if self.page == Some(Page::Track) {
            let body = self.track_view(&g, page_w, window, cx);
            glass_panel(&g).id("track").size_full().rounded(px(20.)).overflow_hidden().when(g.snowy, |d| d.child(super::winter::frost())).when(g.upside, |d| d.child(super::upside::corners())).child(body).into_any_element()
        } else {
            // A file shown in place of the terminals, under the strip of the tab's files.
            let strip = self.docs_strip(&g, cx);
            let content = match self.diff_view(cx).or_else(|| self.doc_view(&g, cx)).or_else(|| self.files_view(&g, window, cx)).or_else(|| self.db_view(&g, window, cx)) {
                Some(doc) => doc,
                None => self.panes(&g, window, cx),
            };
            match strip {
                Some(strip) => div().size_full().flex().flex_col().gap(px(8.)).child(strip).child(div().flex_1().min_h_0().flex().child(content)).into_any_element(),
                None => content,
            }
        };
        // Obsidienne: a page is a slab too; it comes up from below, and the panes after it.
        let paged = self.settings_page.is_some() || self.page.is_some();
        if paged || self.assistant_wide() {
            self.theater.close();
        }
        let panes = if g.obsidian && paged { self.page_slab(&g, panes) } else { panes };
        let local = self.config.settings.sidebar_category == crate::config::Category::Local;
        let files = match self.panel {
            tree::Panel::Files if local && self.island_shown => Some(self.files_panel(window, cx)),
            tree::Panel::Git if local && self.island_shown => Some(self.git_panel(window, cx)),
            _ => None,
        };
        let body = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .gap(px(GAP))
            .pt(px(GAP))
            .px(px(GAP))
            .pb(px(GAP))
            // The island, and under it the music playing in a block of its own.
            .when(self.island_shown, |d| d.child(div().relative().w(px(island_w)).flex_none().flex().flex_col().gap(px(GAP)).child(div().flex_1().min_h_0().flex().flex_col().occlude().capture_any_mouse_down(self.settings_closer(cx)).child(self.island(&g, files, cx))).children(self.update_card(&g, cx).map(|c| div().occlude().capture_any_mouse_down(self.settings_closer(cx)).child(c))).children(self.music_card(&g, window, cx).map(|c| div().occlude().capture_any_mouse_down(self.settings_closer(cx)).child(c))).child(self.island_grip(&g, island_w, cx))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(GAP))
                    // Room for the window's buttons when the island is hidden.
                    .when(!self.island_shown && cfg!(target_os = "macos"), |d| d.pl(px(70.)))
                    .child(div().capture_any_mouse_down(self.settings_closer(cx)).child(self.header(&g, window.is_maximized(), f32::from(window.viewport_size().width) < 1200., cx)))
                    .child(div().flex_1().min_h_0().flex().occlude().child(panes)),
            );
        // A double click on the background (between the island, the header and the panes): the window
        // fills the screen, as a double click on a title bar (macOS: as the system's settings say).
        // What sits on it blocks the pointer (`occlude`), so a click there doesn't reach it.
        // Where Ronnie draws the frame, the band that takes the window along has it (`window_drag`).
        let drags = self.drags_window();
        root = root.child(div().id("backdrop").absolute().top_0().left_0().size_full().on_click(move |ev: &ClickEvent, window, _| {
            if ev.click_count() == 2 && !drags {
                if cfg!(target_os = "macos") {
                    window.titlebar_double_click();
                } else {
                    window.zoom_window();
                }
            }
        }));
        // The background takes the window along, as a title bar. Under
        // its top edge, kept to resize the window from it.
        if self.drags_window() {
            root = root.child(self.window_drag(div().id("backdrop-drag")).absolute().top(px(6.)).left_0().right_0().bottom_0());
        }
        root = root.child(body);
        root = root.children(self.live_front(window));
        // The Christmas theme's fairy lights and sleigh, over the glass.
        root = root.children(self.christmas_front(w, h, cx));
        if self.notifs_open {
            root = root.child(self.notices_panel(cx));
        }
        // A toast's bar empties smoothly while Ronnie is in front, at 30 frames a second (half the work of
        // the screen's rate, the whole window being drawn again each time). Behind another app its time
        // stands still (`notices`): nothing moves, so no frame (coming back to the front redraws).
        if !self.toasts.is_empty() && window.is_window_active() && self.toast_frame.is_none_or(|due| due <= Instant::now()) {
            const TOAST_FRAME: Duration = Duration::from_millis(33);
            self.toast_frame = Some(Instant::now() + TOAST_FRAME);
            self.waker.request_repaint_after(TOAST_FRAME);
        }
        root = root.children(self.toasts_layer(cx));
        let picker = self.island_picker_layer(window, cx);
        let menu = self.menu_layer(window, cx);
        let palette = self.palette_box(cx);
        let projects = self.projects_layer(cx);
        let imports = self.imports_layer(cx);
        self.take_confirm(cx);
        root.children(picker).children(palette).children(projects).children(imports).children(menu).children(self.backup_box(cx)).children(self.share_box(cx)).children(self.keep_box(cx)).children(self.paths_layer(window, cx)).children(self.password_layer(cx)).children(self.claude_list_layer(window, cx)).children(self.assistant_layer(window, cx)).children(self.editor_box(cx)).children(self.tree_dialog_layer(window, cx)).children(self.confirm_box(cx)).children(self.ssh_prompt_box(cx)).children(self.tour_layer(window, cx)).children(self.splash_layer(window, cx))
            // Above everything, as the system's were.
            .children(self.window_lights(window, cx))
            .children(self.resize_edges(window, cx))
    }
}

trait CloneShape {
    fn clone_shape(&self) -> Node;
}

impl CloneShape for Node {
    /// The tree's shape, to lay it out while the tabs are borrowed.
    fn clone_shape(&self) -> Node {
        match self {
            Node::Leaf(id) => Node::Leaf(*id),
            Node::Split { axis, ratio, a, b } => Node::Split { axis: *axis, ratio: *ratio, a: Box::new(a.clone_shape()), b: Box::new(b.clone_shape()) },
        }
    }
}
