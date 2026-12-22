//! A pane's bar (its name, what runs in it, its folder, its shortcuts) and its menu (⚙ or a right
//! click): copy, paste, splits, enlarge, restart, saved commands, Node.js, startup commands, the
//! bar's shortcuts, rename, reopen, close.

use std::path::PathBuf;
use std::time::Instant;

use gpui::{ClickEvent, Context, Entity, FontWeight, MouseButton, MouseDownEvent, Pixels, Point, SharedString, Subscription, Window, div, prelude::*, px};

use super::{Shell, glass_panel, pill, tidy_path, with_alpha_hsla};
use crate::config::Layout;
use crate::pane::{Direction, Node, PaneId};
use crate::terminal::Terminal;
use crate::ui::Look;
use crate::ui::field::{Field, FieldEvent};

/// The bar's shortcuts, each shown or not (Settings › the pane's menu › « Barre du panneau »), as in
/// the egui interface (same keys in the config).
pub(super) const BAR_ITEMS: [&str; 15] = ["usage", "mic", "urls", "node", "forge", "claude", "files", "commands", "search", "relaunch", "reconnect", "health", "zoom", "os", "reboot"];
const BAR_LOCAL: [&str; 11] = ["usage", "mic", "urls", "node", "forge", "claude", "files", "commands", "search", "relaunch", "zoom"];
const BAR_SSH: [&str; 9] = ["os", "health", "claude", "files", "commands", "reconnect", "reboot", "relaunch", "zoom"];

/// What a menu entry does.
#[derive(Clone)]
pub(super) enum PaneAction {
    Copy(PaneId),
    Paste(PaneId),
    CopyPath(PaneId),
    Split(PaneId, Direction),
    Zoom(PaneId),
    Reveal(PaneId),
    Restart(PaneId),
    Relaunch(PaneId),
    Reconnect(PaneId),
    /// The SSH server restarted (asked first).
    Reboot(PaneId),
    /// A file of shared SSH servers to open.
    ImportShared,
    Insert(PaneId, String),
    Node(PaneId, Option<String>),
    BarToggle(&'static str),
    Rename(PaneId),
    Reopen(PaneId, usize),
    Close(PaneId),
    Search(PaneId, bool),
    OpenUrl(String),
    // The island's menus (see island.rs).
    OpenItem(uuid::Uuid),
    ShowTabAt(usize),
    CloseTab(usize),
    TabNewWindow(usize),
    /// A page of the dock in a new window (None: the terminals).
    PageNewWindow(Option<super::Page>),
    /// The files of tab `.0` in a new window.
    FilesNewWindow(usize),
    ItemNewWindow(uuid::Uuid),
    SplitTab(usize, Direction),
    TabColor(usize, Option<ecolor::Color32>),
    ItemColor(uuid::Uuid, Option<ecolor::Color32>),
    RenameTab(usize),
    ToggleGroup(uuid::Uuid),
    Category(crate::config::Category),
    // Managing the profiles, hosts and groups (see items.rs).
    EditItem(uuid::Uuid),
    RenameItem(uuid::Uuid),
    Duplicate(uuid::Uuid),
    DeleteItem(uuid::Uuid),
    MoveItem(uuid::Uuid, Option<uuid::Uuid>),
    NewGroupWith(uuid::Uuid),
    NewHost,
    NewDb,
    AddLocalDb,
    NewGroup(crate::config::GroupKind),
    NewSubgroup(uuid::Uuid),
    ImportSsh(bool),
    RenameGroup(uuid::Uuid),
    DeleteGroup(uuid::Uuid),
    ReconnectTab(usize),
    CloseAll(bool),
    /// The file tree's menus (see tree.rs).
    Tree(super::tree::TreeAction),
    /// The menu of a file's text (see docs.rs).
    DocEdit(crate::ui::code::EditOp),
    /// The file manager's menus (see sftpview.rs).
    Files(super::sftpview::FilesAct),
    Db(super::dbpage::DbAct),
    /// The notes' menus and buttons (see notespage.rs).
    Notes(super::notespage::NotesAct),
    /// The tracking's menus (see trackpage.rs).
    Track(super::trackpage::TrackAct),
    /// The PHP projects' menus and lists (see projpage.rs), the imports of databases (projimports.rs).
    Proj(super::projpage::ProjAct),
    Import(super::projimports::ImportAct),
    /// An SSH tab's terminal or its file manager.
    ToggleFiles(usize, bool),
}

#[derive(Clone)]
pub(super) enum Entry {
    Item { label: String, hint: String, enabled: bool, action: PaneAction, checked: Option<bool>, mono: bool },
    Sub { label: String, entries: Vec<Entry> },
    Note(String),
    /// A row of color dots (the one in use ringed).
    Colors(Vec<(ecolor::Color32, bool, PaneAction)>),
    Separator,
}

impl Entry {
    pub(super) fn item_owned(label: String, action: PaneAction) -> Self {
        Entry::Item { label, hint: String::new(), enabled: true, action, checked: None, mono: false }
    }

    fn item(label: impl Into<String>, hint: impl Into<String>, action: PaneAction) -> Self {
        Entry::Item { label: label.into(), hint: hint.into(), enabled: true, action, checked: None, mono: false }
    }
}

/// A menu open at a point of the window.
pub(super) struct Menu {
    at: Point<Pixels>,
    entries: Vec<Entry>,
    /// The submenu open (its index in `entries`).
    sub: Option<usize>,
}

/// A pane being renamed, in its bar.
pub(super) struct Rename {
    tab: usize,
    pane: PaneId,
    field: Entity<Field>,
    _sub: Subscription,
}

impl Menu {
    pub(super) fn new(at: Point<Pixels>, entries: Vec<Entry>) -> Self {
        Self { at, entries, sub: None }
    }
}

const MENU_W: f32 = 250.0;
const ROW_H: f32 = 28.0;

impl Shell {
    /// The pane's folder, from the root (the home folder as `~` on a server).
    fn pane_path(&self, tab: usize, id: PaneId, cx: &gpui::App) -> Option<String> {
        let t = self.tabs.get(tab)?;
        let term = &t.panes.get(&id)?.read(cx).term;
        if t.ssh.is_none() {
            return term.cwd().map(|p| p.display().to_string());
        }
        // On a server, "~" is the account's home.
        let cwd = term.reported_cwd()?;
        let Some(rest) = cwd.strip_prefix('~').filter(|r| r.is_empty() || r.starts_with('/')) else { return Some(cwd) };
        let user = t.ssh.and_then(|id| self.config.ssh.iter().find(|h| h.id == id)).and_then(|h| h.user.clone());
        let home = user.map(|u| if u == "root" { "/root".into() } else { format!("/home/{u}") });
        Some(home.map_or(cwd.clone(), |h| format!("{}{rest}", h.trim_end_matches('/'))))
    }

    /// The menu of pane `id`, at `at`.
    pub(super) fn open_pane_menu(&mut self, id: PaneId, at: Point<Pixels>, cx: &mut Context<Self>) {
        let index = self.active;
        let Some(tab) = self.tabs.get(index) else { return };
        let t = self.config.settings.language.strings();
        let s = &self.config.settings.shortcuts;
        let local = tab.ssh.is_none();
        let mac = cfg!(target_os = "macos");
        let can_copy = tab.panes.get(&id).is_some_and(|p| p.read(cx).term.selection_text().is_some());
        let (copy, paste) = if s.plain_clipboard { ("Ctrl+C", "Ctrl+V") } else { ("Ctrl+Shift+C", "Ctrl+Shift+V") };
        let mut entries = vec![
            Entry::Item { label: t.copy.into(), hint: if mac { "⌘ C".into() } else { copy.into() }, enabled: can_copy, action: PaneAction::Copy(id), checked: None, mono: false },
            Entry::item(t.paste, if mac { "⌘ V" } else { paste }, PaneAction::Paste(id)),
            Entry::item(t.files_copy_path, "", PaneAction::CopyPath(id)),
            Entry::Separator,
            Entry::item(t.split_right, s.split_right.label(), PaneAction::Split(id, Direction::Right)),
            Entry::item(t.split_down, s.split_down.label(), PaneAction::Split(id, Direction::Down)),
            Entry::item(t.split_left, "", PaneAction::Split(id, Direction::Left)),
            Entry::item(t.split_up, "", PaneAction::Split(id, Direction::Up)),
        ];
        if tab.layout.leaves().len() > 1 {
            let zoomed = tab.zoomed.is_some_and(|(z, _)| z == id);
            entries.push(Entry::item(if zoomed { t.pane_unzoom } else { t.pane_zoom }, s.zoom_pane.label(), PaneAction::Zoom(id)));
        }
        entries.push(Entry::Separator);
        if local {
            entries.push(Entry::item(t.open_location, "", PaneAction::Reveal(id)));
            entries.push(Entry::item(t.restart_shell, "", PaneAction::Restart(id)));
        } else {
            entries.push(Entry::item(t.reconnect, "", PaneAction::Reconnect(id)));
            // The server's settings (address, login, options…).
            if let Some(host) = tab.ssh {
                entries.push(Entry::item_owned(t.edit_server.into(), PaneAction::EditItem(host)));
            }
        }
        entries.push(Entry::Separator);
        let commands = self.saved_commands(index);
        let mut sub: Vec<Entry> = commands
            .into_iter()
            .map(|(name, command)| {
                let mono = name.is_none();
                Entry::Item { label: name.unwrap_or_else(|| command.replace('\n', " ⏎ ")), hint: String::new(), enabled: true, action: PaneAction::Insert(id, command), checked: None, mono }
            })
            .collect();
        if sub.is_empty() {
            sub.push(Entry::Note(t.commands_empty.into()));
        }
        entries.push(Entry::Sub { label: t.commands.into(), entries: sub });
        if local {
            let node = self.node_entries(id, tab.nodes.get(&id).cloned());
            entries.push(Entry::Sub { label: "Node.js".into(), entries: node });
        }
        if tab.startup.contains_key(&id) {
            entries.push(Entry::item(t.startup_relaunch, "", PaneAction::Relaunch(id)));
        }
        let labels: Vec<&str> = t.pane_bar_items.split('|').collect();
        let bar = (if local { &BAR_LOCAL[..] } else { &BAR_SSH[..] })
            .iter()
            .map(|key| {
                let label = BAR_ITEMS.iter().position(|k| k == key).and_then(|i| labels.get(i)).copied().unwrap_or(key);
                Entry::Item { label: label.into(), hint: String::new(), enabled: true, action: PaneAction::BarToggle(key), checked: Some(self.bar_shown(key)), mono: false }
            })
            .collect();
        entries.push(Entry::Sub { label: t.pane_bar.into(), entries: bar });
        entries.push(Entry::Separator);
        // An SSH pane keeps the server's name: not renamed.
        if local {
            entries.push(Entry::item(t.rename_pane, "", PaneAction::Rename(id)));
        }
        let closed_panes = &cx.global::<crate::ui::Shared>().closed_panes;
        if local && tab.db.is_none() && !closed_panes.is_empty() {
            let reopen = closed_panes.iter().enumerate().rev().map(|(k, l)| Entry::item(closed_name(l), "", PaneAction::Reopen(id, k))).collect();
            entries.push(Entry::Sub { label: t.reopen_pane.into(), entries: reopen });
        }
        entries.push(Entry::item(t.close_pane, s.close_pane.label(), PaneAction::Close(id)));
        self.menu = Some(Menu { at, entries, sub: None });
        cx.notify();
    }

    /// Whether a shortcut of the panes' bar is shown.
    pub(super) fn bar_shown(&self, key: &str) -> bool {
        let s = &self.config.settings;
        match key {
            "usage" => s.claude_usage,
            "health" => s.server_health,
            _ => !s.pane_bar_hidden.iter().any(|h| h == key),
        }
    }

    pub(super) fn pane_action(&mut self, action: PaneAction, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let index = self.active;
        let pane = |this: &Self, id: PaneId| this.tabs.get(index).and_then(|t| t.panes.get(&id)).cloned();
        match action {
            PaneAction::Copy(id) => {
                if let Some(text) = pane(self, id).and_then(|p| p.read(cx).term.selection_text()) {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                }
            }
            PaneAction::Paste(id) => {
                if let Some(p) = pane(self, id) {
                    let text = cx.read_from_clipboard().and_then(|c| c.text());
                    p.update(cx, |p, _| p.paste(text));
                }
            }
            PaneAction::CopyPath(id) => {
                if let Some(path) = self.pane_path(index, id, cx) {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(path));
                }
            }
            PaneAction::Split(id, side) => {
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.focused = id;
                }
                self.split(side, window, cx);
                return;
            }
            PaneAction::Zoom(id) => {
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.focused = id;
                }
                self.toggle_zoom(cx);
            }
            PaneAction::Reveal(id) => {
                if let Some(dir) = pane(self, id).and_then(|p| p.read(cx).term.cwd()) {
                    crate::config::open_folder(&dir);
                }
            }
            PaneAction::Restart(id) => self.relaunch(index, id, false, cx),
            PaneAction::Relaunch(id) => self.relaunch(index, id, true, cx),
            PaneAction::Reconnect(id) => self.reconnect(index, &[id], cx),
            PaneAction::Reboot(id) => {
                let host = self.tabs.get(index).and_then(|t| t.ssh).and_then(|h| self.config.ssh.iter().find(|x| x.id == h));
                if let Some(host) = host {
                    // As root, no sudo.
                    let command = if host.user.as_deref() == Some("root") { "reboot" } else { "sudo reboot" };
                    self.confirm = Some(super::overlays::Confirm::Reboot { tab: index, pane: id, host: host.name.clone(), command: command.to_owned() });
                }
            }
            PaneAction::Insert(id, command) => {
                if let Some(p) = pane(self, id) {
                    p.update(cx, |p, _| p.term.paste_text(&command));
                }
            }
            PaneAction::Node(id, version) => {
                if let Some(tab) = self.tabs.get_mut(index) {
                    let history = *tab.histories.entry(id).or_insert_with(uuid::Uuid::new_v4);
                    crate::node::set_pane(history, version.as_deref());
                    match version {
                        Some(v) => tab.nodes.insert(id, v),
                        None => tab.nodes.remove(&id),
                    };
                }
            }
            PaneAction::BarToggle(key) => {
                let s = &mut self.config.settings;
                match key {
                    "usage" => s.claude_usage = !s.claude_usage,
                    "health" => s.server_health = !s.server_health,
                    _ => {
                        if s.pane_bar_hidden.iter().any(|h| h == key) {
                            s.pane_bar_hidden.retain(|h| h != key);
                        } else {
                            s.pane_bar_hidden.push(key.to_owned());
                        }
                    }
                }
            }
            PaneAction::Rename(id) => {
                self.start_rename(id, window, cx);
                return;
            }
            PaneAction::Reopen(id, k) => self.reopen_pane(index, id, k, cx),
            PaneAction::Close(id) => {
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.focused = id;
                }
                self.close_pane(window, cx);
                return;
            }
            PaneAction::Search(id, text) => {
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.focused = id;
                }
                self.open_search(text, window, cx);
                return;
            }
            PaneAction::OpenUrl(url) => crate::terminal::open_url(&url),
            other => {
                self.island_action(other, window, cx);
                return;
            }
        }
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// Starts pane `id` again (a fresh shell, where it was) and, with `startup`, types its startup
    /// commands once ready.
    pub(super) fn relaunch(&mut self, index: usize, id: PaneId, startup: bool, cx: &mut Context<Self>) {
        let launch = self.launch_for(index);
        let connecting = self.connecting_for(index);
        let waker = self.waker.clone();
        let Some(tab) = self.tabs.get_mut(index) else { return };
        let cwd: Option<PathBuf> = tab.panes.get(&id).and_then(|p| p.read(cx).term.cwd()).or_else(|| tab.cwds.get(&id).cloned());
        let history = *tab.histories.entry(id).or_insert_with(uuid::Uuid::new_v4);
        if launch.is_none() {
            crate::node::set_pane(history, tab.nodes.get(&id).map(String::as_str));
        }
        match Terminal::local(&waker, cwd.as_deref(), launch.as_ref(), crate::shell::history_path(history).as_deref(), None) {
            Ok(mut term) => {
                term.remote = launch.is_some();
                let view = cx.new(|cx| {
                    let mut pane = crate::ui::pane::TermPane::new(term, cx);
                    pane.connecting = connecting;
                    pane
                });
                tab.panes.insert(id, view);
                tab.pending.retain(|p| *p != id);
                if startup {
                    tab.startup_due.insert(id, Instant::now());
                } else {
                    tab.startup_due.remove(&id);
                }
                tab.focused = id;
            }
            Err(e) => self.errors.push(format!("{e:#}")),
        }
        self.allow_ssh_panes(index, cx);
    }

    /// Reconnects SSH panes: a new session in their place.
    pub(super) fn reconnect(&mut self, index: usize, panes: &[PaneId], cx: &mut Context<Self>) {
        // A login refused before is tried again.
        if let Some(host) = self.tabs.get(index).and_then(|t| t.ssh) {
            cx.global_mut::<crate::ui::Shared>().health.retry(host);
        }
        let launch = self.launch_for(index);
        let connecting = self.connecting_for(index);
        let waker = self.waker.clone();
        let Some(tab) = self.tabs.get_mut(index) else { return };
        for &id in panes {
            let history = *tab.histories.entry(id).or_insert_with(uuid::Uuid::new_v4);
            match Terminal::local(&waker, None, launch.as_ref(), crate::shell::history_path(history).as_deref(), None) {
                Ok(mut term) => {
                    term.remote = true;
                    let connecting = connecting.clone();
                    let view = cx.new(|cx| {
                        let mut pane = crate::ui::pane::TermPane::new(term, cx);
                        pane.connecting = connecting;
                        pane
                    });
                    tab.panes.insert(id, view);
                    tab.pending.retain(|p| *p != id);
                }
                Err(e) => self.errors.push(format!("{e:#}")),
            }
        }
        self.allow_ssh_panes(index, cx);
    }

    /// Opens closed pane `k` beside pane `at`.
    fn reopen_pane(&mut self, index: usize, at: PaneId, k: usize, cx: &mut Context<Self>) {
        let closed = &mut cx.global_mut::<crate::ui::Shared>().closed_panes;
        if k >= closed.len() || index >= self.tabs.len() {
            return;
        }
        let state = closed.remove(k);
        let mut tab = std::mem::replace(&mut self.tabs[index], super::Tab::new(Node::Leaf(0)));
        let node = Self::build(&state, &mut tab, cx);
        if let Node::Leaf(id) = node {
            tab.layout.split(at, id, Direction::Right);
            tab.pending.push(id);
            tab.focused = id;
        }
        self.tabs[index] = tab;
        self.start_pending(index, cx);
    }

    /// The commands offered in tab `index`: its own (its profile's or host's) first, then the general
    /// ones; each with its name, if given.
    pub(super) fn saved_commands(&self, index: usize) -> Vec<(Option<String>, String)> {
        let tab = self.tabs.get(index);
        let mut all: Vec<String> = tab
            .and_then(|t| {
                if let Some(host) = t.ssh.and_then(|id| self.config.ssh.iter().find(|h| h.id == id)) {
                    return Some(host.commands.clone());
                }
                t.profile.and_then(|id| self.config.profiles.iter().find(|p| p.id == id)).map(|p| p.commands.clone())
            })
            .unwrap_or_default();
        for c in &self.config.commands {
            if !all.contains(c) {
                all.push(c.clone());
            }
        }
        all.into_iter().map(|c| (self.config.command_names.get(&c).cloned(), c)).collect()
    }

    fn start_rename(&mut self, id: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        let Some(tab) = self.tabs.get_mut(index) else { return };
        tab.focused = id;
        let current = tab.names.get(&id).cloned().unwrap_or_default();
        let t = self.config.settings.language.strings();
        let field = cx.new(|cx| {
            let mut f = Field::new(t.rename_pane, cx);
            f.set_text(current, cx);
            f
        });
        let sub = cx.subscribe_in(&field, window, move |this, field, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Submit { .. } => {
                let name = field.read(cx).text().trim().to_owned();
                if let Some(r) = this.rename.take()
                    && let Some(tab) = this.tabs.get_mut(r.tab)
                {
                    if name.is_empty() {
                        tab.names.remove(&r.pane);
                    } else {
                        tab.names.insert(r.pane, name);
                    }
                }
                this.focus_pane(window, cx);
                cx.notify();
            }
            FieldEvent::Cancel => {
                this.rename = None;
                this.focus_pane(window, cx);
                cx.notify();
            }
            _ => {}
        });
        window.focus(&field.read(cx).focus.clone());
        self.rename = Some(Rename { tab: index, pane: id, field, _sub: sub });
        cx.notify();
    }

    /// The bar over pane `id`.
    pub(super) fn pane_bar(&self, id: PaneId, focused: bool, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let index = self.active;
        let tab = &self.tabs[index];
        let local = tab.ssh.is_none();
        let pane = tab.panes.get(&id).cloned();
        // A name given before SSH panes could no longer be renamed is not shown.
        let name = tab.names.get(&id).filter(|_| local).cloned();
        let title = name.or_else(|| pane.as_ref().and_then(|p| p.read(cx).term.title().map(str::to_owned))).unwrap_or_else(|| "Terminal".to_owned());
        let program = pane.as_ref().and_then(|p| p.update(cx, |p, _| p.term.live_program().map(str::to_owned)));
        let cwd = if self.config.settings.show_cwd { pane.as_ref().and_then(|p| p.read(cx).term.cwd()).map(|p| tidy_path(&p)) } else { None };
        let urls: Vec<String> = if local && self.bar_shown("urls") { pane.as_ref().map(|p| p.update(cx, |p, _| p.term.local_urls().iter().map(|u| u.url.clone()).collect())).unwrap_or_default() } else { Vec::new() };
        let node = tab.nodes.get(&id).cloned().filter(|_| local && self.bar_shown("node"));
        let zoom = (tab.layout.leaves().len() > 1 && self.bar_shown("zoom")).then(|| tab.zoomed.is_some_and(|(z, _)| z == id));
        let startup = tab.startup.contains_key(&id) && self.bar_shown("relaunch");
        let renaming = self.rename.as_ref().filter(|r| r.tab == index && r.pane == id).map(|r| r.field.clone());
        // Claude Code in the foreground: its plan's usage, once known.
        let claude_running = local && pane.as_ref().is_some_and(|p| p.update(cx, |p, _| p.term.live_program().is_some_and(crate::claude::is_claude)));
        let token = claude_running.then(|| pane.as_ref().and_then(|p| p.read(cx).term.token().map(str::to_owned))).flatten();
        // Which account: Perso, Pro… (this computer having several).
        let account = if claude_running { self.account_badge(id, token.as_deref(), cx) } else { None };
        let usage = if claude_running && self.config.settings.claude_usage && self.bar_shown("usage") { self.usage_badge(id, token.as_deref(), cx) } else { None };
        // The GitHub or GitLab page of the folder's repository.
        let forge = if local && self.bar_shown("forge") { pane.as_ref().and_then(|p| p.read(cx).term.cwd()).and_then(|d| crate::gitcore::git_root(&d)).and_then(|r| crate::gitcore::forge(&r)) } else { None };
        // An SSH server's health.
        let health = tab.ssh.filter(|_| self.config.settings.server_health && self.bar_shown("health")).and_then(|host| self.health_badge(host, id, &g, cx));
        // Its system, and the updates waiting (read by the same quiet connection).
        let os = tab.ssh.filter(|_| self.config.settings.server_health && self.bar_shown("os")).and_then(|host| self.os_badge(host, id, &g, cx));
        // Dictation to Claude, where the system can.
        let mic = (claude_running && crate::voice::supported() && self.bar_shown("mic")).then(|| self.mic_button(id, &g, cx));
        let _ = window;

        let icon = |key: (&'static str, PaneId), glyph: &'static str, tip: SharedString, action: PaneAction| {
            let group = SharedString::from(format!("{}-{}", key.0, key.1));
            div()
                .id(group.clone())
                .group(group.clone())
                .size(px(26.))
                .flex_none()
                .rounded(px(9.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(g.muted)
                .cursor_pointer()
                .hover(|s| s.bg(g.hover).text_color(g.text))
                .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.pane_action(action.clone(), window, cx);
                }))
                .child(crate::ui::icons::icon(glyph, 15., g.muted).group_hover(group, |s| s.text_color(g.text)))
        };
        let s = &self.config.settings.shortcuts;

        let mut bar = div()
            .id(("bar", id as usize))
            .h(px(super::PANE_HEAD))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(16.))
            .pr(px(8.))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    this.open_pane_menu(id, ev.position, cx);
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                // A double click: enlarged with other panes, renamed alone (not over SSH).
                if ev.click_count() >= 2 {
                    let tab = this.tabs.get(this.active);
                    let several = tab.is_some_and(|t| t.layout.leaves().len() > 1);
                    let ssh = tab.is_some_and(|t| t.ssh.is_some());
                    if several {
                        this.pane_action(PaneAction::Zoom(id), window, cx);
                    } else if !ssh {
                        this.pane_action(PaneAction::Rename(id), window, cx);
                    }
                }
            }))
            .child(if g.obsidian { super::obsidian::dot(9., if focused { g.accent } else { g.muted }, focused) } else { div().size(px(8.)).flex_none().rounded_full().bg(if focused { g.accent } else { g.muted }) });
        // Dragged by its bar to another place, with other panes beside it (not enlarged, not being renamed).
        let draggable = tab.layout.leaves().len() > 1 && tab.zoomed.is_none() && renaming.is_none() && !self.piled();
        let dragged = super::PaneDrag(id, title.clone());
        bar = bar.when(draggable, |d| d.on_drag(dragged, |d, _, _, cx| cx.new(|_| super::islanddrag::DragChip::new(d.1.clone().into(), 1))));
        bar = match renaming {
            Some(field) => bar.child(div().w(px(200.)).px(px(8.)).py(px(3.)).rounded(px(8.)).bg(g.hover).border_1().border_color(g.accent).child(field)),
            None => bar.child(div().font_weight(FontWeight::SEMIBOLD).when(g.obsidian, |d| d.font_family(super::obsidian::WIDE).font_weight(FontWeight::NORMAL).text_size(px(13.5))).whitespace_nowrap().overflow_hidden().text_ellipsis().max_w(px(260.)).child(title)),
        };
        bar = bar.when_some(program, |d, p| d.child(pill(p, g.text, g.hover, g.edge)));
        if let Some(v) = node {
            let green = gpui::hsla(0.33, 0.6, 0.55, 1.0);
            bar = bar.child(
                div()
                    .id(("b-node", id as usize))
                    .flex_none()
                    .cursor_pointer()
                    .tooltip(move |_, cx| cx.new(|_| Tip(t.pane_node_tip.into())).into())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let current = this.tabs.get(this.active).and_then(|t| t.nodes.get(&id).cloned());
                            let entries = this.node_entries(id, current);
                            this.menu = Some(Menu { at: ev.position, entries, sub: None });
                            cx.notify();
                        }),
                    )
                    .child(pill(format!("⬢ {v}"), green, with_alpha_hsla(gpui::hsla(0.33, 0.6, 0.45, 1.0), 0.15), with_alpha_hsla(gpui::hsla(0.33, 0.6, 0.45, 1.0), 0.4))),
            );
        }
        for (k, url) in urls.into_iter().enumerate().take(3) {
            let shown = url.trim_start_matches("http://").trim_start_matches("https://").to_owned();
            bar = bar.child(
                div()
                    .id(SharedString::from(format!("url-{id}-{k}")))
                    .px(px(10.))
                    .py(px(3.))
                    .rounded_full()
                    .text_size(px(12.))
                    .bg(with_alpha_hsla(g.accent, 0.15))
                    .text_color(g.accent)
                    .cursor_pointer()
                    .hover(|s| s.bg(with_alpha_hsla(g.accent, 0.3)))
                    .tooltip({
                        let tip = SharedString::from(format!("{}\n{url}", t.pane_url_tip));
                        move |_, cx| cx.new(|_| Tip(tip.clone())).into()
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.pane_action(PaneAction::OpenUrl(url.clone()), window, cx)))
                    .child(shown),
            );
        }
        bar = bar.child(div().flex_1().min_w_0().flex().justify_end().when_some(cwd, |d, c| d.child(div().text_size(px(12.)).text_color(g.muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(c))));
        bar = bar.children(os);
        bar = bar.children(health);
        bar = bar.children(account).children(usage);
        bar = bar.children(mic);
        if let Some(forge) = forge {
            let tip = SharedString::from(format!("{}\n{}", forge.name, forge.url));
            let url = forge.url.clone();
            let logo = match forge.kind {
                crate::gitcore::ForgeKind::GitHub => super::claudelist::github_mark(17.).into_any_element(),
                crate::gitcore::ForgeKind::GitLab => super::claudelist::gitlab_mark(15.).into_any_element(),
            };
            bar = bar.child(
                div()
                    .id(("b-forge", id as usize))
                    .size(px(26.))
                    .flex_none()
                    .rounded(px(9.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .opacity(0.8)
                    .hover(|s| s.bg(g.hover).opacity(1.))
                    .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, _| crate::terminal::open_url(&url))
                    .child(logo),
            );
        }
        // Claude Code on the server, its conversations kept here.
        if !local && self.bar_shown("claude") {
            let open = self.claude_list.as_ref().is_some_and(|l| l.pane() == id);
            bar = bar.child(
                div()
                    .id(("b-ssh-claude", id as usize))
                    .size(px(26.))
                    .flex_none()
                    .rounded(px(9.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(open, |d| d.bg(g.hover))
                    .hover(|s| s.bg(g.hover))
                    .tooltip(move |_, cx| cx.new(|_| Tip(t.ssh_claude_tip.into())).into())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.ssh_claude_button(id, ev.position, window, cx);
                        }),
                    )
                    .child(super::claudelist::claude_mark(15.)),
            );
        }
        if local && self.claude_installed && self.bar_shown("claude") {
            let open = self.claude_list.as_ref().is_some_and(|l| l.pane() == id);
            bar = bar.child(
                div()
                    .id(("b-claude", id as usize))
                    .size(px(26.))
                    .flex_none()
                    .rounded(px(9.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(open, |d| d.bg(g.hover))
                    .hover(|s| s.bg(g.hover))
                    .tooltip(move |_, cx| cx.new(|_| Tip(t.claude_history_tip.into())).into())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.claude_button(id, ev.position, window, cx);
                        }),
                    )
                    .child(super::claudelist::claude_mark(15.)),
            );
        }
        // The files: an SSH tab's file manager (FileZilla style), a local tab's tree in the island.
        if self.bar_shown("files") {
            let tip = format!("{}  {}", if local { t.files_open_here } else { t.files_open }, s.toggle_files.label());
            bar = bar.child(icon(("b-files", id), "folder-open", tip.into(), PaneAction::ToggleFiles(index, true))
            // This pane's folder, even when another pane was in front.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, _| {
                    if let Some(tab) = this.tabs.get_mut(index) {
                        tab.focused = id;
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    let t = this.config.settings.language.strings();
                    this.menu = Some(Menu::new(ev.position, vec![Entry::item_owned(t.new_window_open.into(), PaneAction::FilesNewWindow(index))]));
                    cx.stop_propagation();
                    cx.notify();
                }),
            ));
        }
        if self.bar_shown("search") && local {
            bar = bar.child(icon(("b-search", id), "search", format!("{}  {}", t.search_text, s.find_text.label()).into(), PaneAction::Search(id, true)));
        }
        if self.bar_shown("commands") {
            bar = bar.child(
                div()
                    .id(("b-cmd", id as usize))
                    .group("b-cmd")
                    .size(px(26.))
                    .flex_none()
                    .rounded(px(9.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.))
                    .text_color(g.muted)
                    .cursor_pointer()
                    .hover(|s| s.bg(g.hover).text_color(g.text))
                    .tooltip(move |_, cx| cx.new(|_| Tip(t.pane_commands_tip.into())).into())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_commands_menu(id, ev.position, cx);
                        }),
                    )
                    .child(crate::ui::icons::icon("zap", 15., g.muted).group_hover("b-cmd", |s| s.text_color(g.text))),
            );
        }
        if startup {
            bar = bar.child(icon(("b-relaunch", id), "refresh", t.startup_relaunch.into(), PaneAction::Relaunch(id)));
        }
        if !local && self.bar_shown("reconnect") {
            bar = bar.child(icon(("b-reconnect", id), "plug", t.reconnect.into(), PaneAction::Reconnect(id)));
        }
        if !local && self.bar_shown("reboot") {
            bar = bar.child(icon(("b-reboot", id), "power", t.reboot_server.into(), PaneAction::Reboot(id)));
        }
        if let Some(zoomed) = zoom {
            bar = bar.child(icon(("b-zoom", id), if zoomed { "minimize" } else { "maximize" }, format!("{}  {}", if zoomed { t.pane_unzoom } else { t.pane_zoom }, s.zoom_pane.label()).into(), PaneAction::Zoom(id)));
        }
        bar.child(
            div()
                .id(("b-gear", id as usize))
                .group("b-gear")
                .size(px(26.))
                .flex_none()
                .rounded(px(9.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(g.muted)
                .cursor_pointer()
                .hover(|s| s.bg(g.hover).text_color(g.text))
                .tooltip(move |_, cx| cx.new(|_| Tip(t.pane_settings_tip.into())).into())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_pane_menu(id, ev.position, cx);
                    }),
                )
                .child(crate::ui::icons::icon("settings", 15., g.muted).group_hover("b-gear", |s| s.text_color(g.text))),
        )
    }

    /// The Node.js versions to pick for pane `id` (`current`: its own).
    fn node_entries(&self, id: PaneId, current: Option<String>) -> Vec<Entry> {
        let t = self.config.settings.language.strings();
        let installed = crate::node::installed();
        let mut node = vec![Entry::Item { label: t.node_system.into(), hint: String::new(), enabled: true, action: PaneAction::Node(id, None), checked: Some(current.is_none()), mono: false }];
        for v in &installed {
            node.push(Entry::Item { label: v.clone(), hint: String::new(), enabled: true, action: PaneAction::Node(id, Some(v.clone())), checked: Some(current.as_deref() == Some(v.as_str())), mono: true });
        }
        // Picked but deleted since: said so.
        if let Some(gone) = current.as_deref().filter(|c| !installed.iter().any(|v| v == c)) {
            node.push(Entry::Note(t.node_missing.replace("{v}", gone)));
        }
        node
    }

    /// The ⚡ menu: the saved commands, written at the prompt (not run).
    fn open_commands_menu(&mut self, id: PaneId, at: Point<Pixels>, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let mut entries: Vec<Entry> = self
            .saved_commands(self.active)
            .into_iter()
            .map(|(name, command)| {
                let mono = name.is_none();
                Entry::Item { label: name.unwrap_or_else(|| command.replace('\n', " ⏎ ")), hint: String::new(), enabled: true, action: PaneAction::Insert(id, command), checked: None, mono }
            })
            .collect();
        if entries.is_empty() {
            entries.push(Entry::Note(t.commands_empty.into()));
        }
        self.menu = Some(Menu { at, entries, sub: None });
        cx.notify();
    }

    /// The menu open, over everything; a click elsewhere closes it.
    pub(super) fn menu_layer(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let menu = self.menu.as_ref()?;
        let g = cx.global::<Look>().glass.clone();
        let vp = window.viewport_size();
        let (vw, vh) = (f32::from(vp.width), f32::from(vp.height));
        let height = |entries: &[Entry]| entries.iter().map(|e| if matches!(e, Entry::Separator) { 9.0 } else { ROW_H }).sum::<f32>() + 12.0;
        // As wide as its longest line needs (never under MENU_W): a label is not cut.
        let font = window.text_style().font();
        let mut width = |entries: &[Entry]| {
            let mut measure = |text: &str, size: f32| -> f32 {
                if text.is_empty() {
                    return 0.0;
                }
                let run = gpui::TextRun { len: text.len(), font: font.clone(), color: g.text, background_color: None, underline: None, strikethrough: None };
                f32::from(window.text_system().shape_line(SharedString::from(text.to_owned()), px(size), &[run], None).width)
            };
            let widest = entries
                .iter()
                .map(|e| match e {
                    // Monospace letters are wider: a margin.
                    Entry::Item { label, hint, checked, mono, .. } => measure(label, 13.) * if *mono { 1.25 } else { 1. } + measure(hint, 11.5) + if hint.is_empty() { 0. } else { 8. } + if checked.is_some() { 22. } else { 0. },
                    Entry::Sub { label, .. } => measure(label, 13.) + 22.,
                    Entry::Note(text) => measure(text, 12.5),
                    _ => 0.,
                })
                .fold(0.0, f32::max);
            (widest + 20.0 + 12.0 + 6.0).clamp(MENU_W, 460.0).min(vw - 16.0)
        };
        let main_w = width(&menu.entries);
        let place = |x: f32, y: f32, h: f32, w: f32| (x.min(vw - w - 8.0).max(8.0), if y + h > vh - 8.0 { (vh - 8.0 - h).max(8.0) } else { y });
        let (x, y) = place(f32::from(menu.at.x), f32::from(menu.at.y), height(&menu.entries), main_w);

        let panel = |entries: &[Entry], level: usize, w: f32, cx: &mut Context<Self>| {
            let rows = entries.iter().enumerate().map(|(i, e)| {
                let id = SharedString::from(format!("m{level}-{i}"));
                match e {
                    Entry::Separator => div().id(id).h(px(9.)).flex().items_center().child(div().h(px(1.)).w_full().bg(g.edge)),
                    Entry::Note(text) => div().id(id).h(px(ROW_H)).px(px(10.)).flex().items_center().text_size(px(12.5)).text_color(g.muted).child(text.clone()),
                    Entry::Colors(colors) => div().id(id).h(px(ROW_H)).px(px(10.)).flex().items_center().gap(px(6.)).children(colors.iter().enumerate().map(|(k, (color, on, action))| {
                        let action = action.clone();
                        let c = crate::ui::colors::hsla(*color);
                        div()
                            .id(("dot", k))
                            .size(px(18.))
                            .rounded_full()
                            .border_2()
                            .border_color(if *on { g.text } else { gpui::transparent_black() })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.border_color(g.muted))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.pane_action(action.clone(), window, cx)))
                            .child(div().size(px(12.)).rounded_full().bg(c))
                    })),
                    Entry::Item { label, hint, enabled, action, checked, mono } => {
                        let action = action.clone();
                        let row = div()
                            .id(id)
                            .h(px(ROW_H))
                            .px(px(10.))
                            .rounded(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(13.))
                            .when(*mono, |d| d.font_family(crate::ui::pane::mono_font()).text_size(px(12.5)))
                            .when(!*enabled, |d| d.text_color(g.muted))
                            .when(*enabled, |d| {
                                d.cursor_pointer().hover(|s| s.bg(g.hover)).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.pane_action(action.clone(), window, cx)))
                            })
                            .when(level == 0, |d| {
                                d.on_mouse_move(cx.listener(|this, _, _, cx| {
                                    if let Some(m) = this.menu.as_mut()
                                        && m.sub.is_some()
                                    {
                                        m.sub = None;
                                        cx.notify();
                                    }
                                }))
                            });
                        let row = match checked {
                            Some(on) => row.child(div().w(px(14.)).text_color(g.accent).child(if *on { "✓" } else { "" })),
                            None => row,
                        };
                        row.child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(label.clone())).child(div().text_size(px(11.5)).text_color(g.muted).child(hint.clone()))
                    }
                    Entry::Sub { label, .. } => {
                        let open = menu.sub == Some(i);
                        div()
                            .id(id)
                            .h(px(ROW_H))
                            .px(px(10.))
                            .rounded(px(8.))
                            .flex()
                            .items_center()
                            .text_size(px(13.))
                            .cursor_pointer()
                            .when(open, |d| d.bg(g.hover))
                            .hover(|s| s.bg(g.hover))
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if let Some(m) = this.menu.as_mut()
                                    && m.sub != Some(i)
                                {
                                    m.sub = Some(i);
                                    cx.notify();
                                }
                            }))
                            .child(div().flex_1().child(label.clone()))
                            .child(div().text_color(g.muted).child("›"))
                    }
                }
            });
            glass_panel(&g).bg(with_alpha_hsla(g.panel, 0.97)).w(px(w)).p(px(6.)).rounded(px(14.)).flex().flex_col().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).children(rows)
        };

        let mut layer = div()
            .id("menu-layer")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.menu = None;
                    this.focus_pane(window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.menu = None;
                    cx.notify();
                }),
            )
            .child(div().absolute().left(px(x)).top(px(y)).child(panel(&menu.entries, 0, main_w, cx)));
        if let Some(i) = menu.sub
            && let Some(Entry::Sub { entries, .. }) = menu.entries.get(i)
        {
            let top = y + 6.0 + menu.entries[..i].iter().map(|e| if matches!(e, Entry::Separator) { 9.0 } else { ROW_H }).sum::<f32>() - 6.0;
            let sub_w = width(entries);
            let right = x + main_w - 4.0;
            let sx = if right + sub_w > vw - 8.0 { x - sub_w + 4.0 } else { right };
            let (_, sy) = place(sx, top, height(entries), sub_w);
            layer = layer.child(div().absolute().left(px(sx)).top(px(sy)).child(panel(entries, 1, sub_w, cx)));
        }
        Some(layer.into_any_element())
    }
}

/// The name a closed pane is listed by.
fn closed_name(layout: &Layout) -> String {
    match layout {
        Layout::Pane { name: Some(n), .. } => n.clone(),
        Layout::Pane { cwd, .. } => cwd.as_ref().and_then(|c| c.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Terminal".into()),
        Layout::Split { .. } => String::new(),
    }
}

/// A tooltip: a line of text on glass.
pub(super) struct Tip(pub SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let g = cx.global::<Look>().glass.clone();
        div().px(px(10.)).py(px(5.)).rounded(px(8.)).bg(with_alpha_hsla(g.panel, 0.97)).border_1().border_color(g.edge).text_size(px(12.)).text_color(g.text).font_family(crate::ui::ui_font()).child(self.0.clone())
    }
}
