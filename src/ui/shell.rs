//! The window in the « Verre » look: the wallpaper, the island on the left (the tabs as cards), the
//! header (where the tab is, the search, the machine's state), the panes of the tab shown, split as
//! saved, and the dock at the bottom.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, BoxShadow, ClickEvent, Context, CursorStyle, Entity, FocusHandle, FontWeight, Hsla, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent, SharedString, Window, WindowBackgroundAppearance, div, point,
    prelude::*, px, relative,
};
use uuid::Uuid;

mod overlays;

use super::colors::{self, Glass, hex};
use super::pane::TermPane;
use super::{Look, keys};
use crate::config::{self, Config, Layout, Session, SessionTab, TabState};
use crate::pane::{Axis, Direction, Node, PaneId};
use crate::terminal::Terminal;
use crate::waker::Waker;

/// Space around and between the panes of glass.
const GAP: f32 = 14.0;
const ISLAND_W: f32 = 280.0;
const HEADER_H: f32 = 64.0;
/// Height kept free at the bottom for the dock.
const DOCK_SPACE: f32 = 92.0;
const PANE_HEAD: f32 = 38.0;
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
    nodes: HashMap<PaneId, String>,
    /// Panes whose shell starts the first time the tab is shown.
    pending: Vec<PaneId>,
    root: Option<PathBuf>,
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
            nodes: HashMap::new(),
            pending: Vec::new(),
            root: None,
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

pub struct Shell {
    config: Config,
    saved_config: Config,
    saved_session: Session,
    closed: Vec<SessionTab>,
    closed_panes: Vec<Layout>,
    tabs: Vec<Tab>,
    active: usize,
    next_pane: PaneId,
    waker: Waker,
    askpass: crate::askpass::Server,
    sysmon: crate::sysmon::Monitor,
    /// Notices of what went wrong (a session that couldn't be read…), shown in the notifications.
    errors: Vec<String>,
    notifs_open: bool,
    island_shown: bool,
    focus: FocusHandle,
    divider: Option<DividerDrag>,
    /// Where each split was laid out last frame (its key, its bounds), for dragging its divider.
    split_bounds: std::rc::Rc<std::cell::RefCell<HashMap<PaneId, gpui::Bounds<gpui::Pixels>>>>,
    last_scrollback_save: Instant,
    scrollback_seq: HashMap<Uuid, u64>,
    search: Option<overlays::Search>,
    confirm: Option<overlays::Confirm>,
}

impl Shell {
    pub fn new(session: Session, config: Config, waker: Waker, errors: Vec<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        let askpass = crate::askpass::Server::start();
        let sysmon = crate::sysmon::Monitor::start(&waker);
        let mut shell = Self {
            saved_config: config.clone(),
            config,
            saved_session: session.clone(),
            closed: session.closed.clone(),
            closed_panes: session.closed_panes.clone(),
            tabs: Vec::new(),
            active: 0,
            next_pane: 1,
            waker,
            askpass,
            sysmon,
            errors,
            notifs_open: false,
            island_shown: true,
            focus: cx.focus_handle(),
            divider: None,
            split_bounds: Default::default(),
            last_scrollback_save: Instant::now(),
            scrollback_seq: HashMap::new(),
            search: None,
            confirm: None,
        };
        shell.migrate_shortcuts();
        shell.restore_tabs(&session.tabs, session.active);
        if shell.tabs.is_empty() {
            shell.new_tab_in(None, cx);
        }
        shell.show(shell.active, window, cx);

        // Saved every second when something changed; the screens of the terminals every minute.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |this, cx| this.sync(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.on_app_quit(|this, cx| {
            this.save_scrollbacks(true, cx);
            this.sync(cx);
            crate::askpass::cleanup();
            async {}
        })
        .detach();
        shell
    }

    /// ⌘ K opens the palette now: clearing the terminal moves to ⌘ ⇧ K for those who kept the old key.
    fn migrate_shortcuts(&mut self) {
        let old = config::Shortcut::command('K');
        if self.config.settings.shortcuts.clear_pane == old {
            self.config.settings.shortcuts.clear_pane = config::Shortcut(if cfg!(target_os = "macos") { "Cmd+Shift+K" } else { "Ctrl+Alt+Shift+K" }.into());
        }
    }

    fn restore_tabs(&mut self, tabs: &[SessionTab], active: usize) {
        for tab in tabs {
            // A profile tab starts from its profile: it may have been edited in config.json since.
            let profile = tab.profile.and_then(|id| self.config.profiles.iter().find(|p| p.id == id));
            let state = profile.map_or_else(|| tab.tab.clone(), |p| p.tab.clone());
            let profile = profile.map(|p| p.id);
            self.open_tab(&state, profile);
            if let Some(last) = self.tabs.last_mut() {
                last.ssh = tab.ssh.filter(|id| self.config.ssh.iter().any(|h| h.id == *id));
                last.db = tab.db.filter(|id| self.config.databases.iter().any(|c| c.id == *id));
            }
        }
        self.active = active.min(self.tabs.len().saturating_sub(1));
    }

    fn open_tab(&mut self, state: &TabState, profile: Option<Uuid>) {
        let mut tab = Tab::new(Node::Leaf(0));
        tab.layout = self.build(&state.layout, &mut tab);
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
    fn build(&mut self, layout: &Layout, tab: &mut Tab) -> Node {
        match layout {
            Layout::Pane { cwd, history, name, startup, node } => {
                let id = self.next_pane;
                self.next_pane += 1;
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
            Layout::Split { axis, ratio, a, b } => Node::Split { axis: *axis, ratio: ratio.clamp(0.1, 0.9), a: Box::new(self.build(a, tab)), b: Box::new(self.build(b, tab)) },
        }
    }

    /// What a new pane of tab `index` runs: an ssh session for SSH tabs, the user's shell otherwise.
    fn launch_for(&self, index: usize) -> Option<crate::ssh::Launch> {
        let id = self.tabs.get(index)?.ssh?;
        Some(self.config.ssh.iter().find(|h| h.id == id)?.session_command())
    }

    /// Starts the shells of a tab's panes that haven't run yet.
    fn start_pending(&mut self, index: usize, cx: &mut Context<Self>) {
        let launch = self.launch_for(index);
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
                Ok(term) => {
                    let pane = cx.new(|cx| TermPane::new(term, cx));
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
                self.askpass.allow(pid, host);
            }
        }
    }

    /// Shows tab `index`, its shells started, its focused pane given the keyboard.
    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.active = index;
        self.start_pending(index, cx);
        self.focus_pane(window, cx);
        cx.notify();
    }

    fn focus_pane(&self, window: &mut Window, cx: &Context<Self>) {
        if let Some(pane) = self.tabs.get(self.active).and_then(|t| t.panes.get(&t.focused)) {
            window.focus(&pane.read(cx).focus);
        }
    }

    /// A new local tab, its terminal in `cwd`.
    fn new_tab_in(&mut self, cwd: Option<PathBuf>, cx: &mut Context<Self>) {
        let id = self.next_pane;
        self.next_pane += 1;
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
        let launch = self.launch_for(index);
        let id = self.next_pane;
        self.next_pane += 1;
        let Some(tab) = self.tabs.get_mut(index) else { return };
        let focused = tab.focused;
        let cwd = if launch.is_none() { tab.panes.get(&focused).and_then(|p| p.read(cx).term.cwd()) } else { None };
        if !tab.layout.split(focused, id, side) {
            return;
        }
        if let Some(cwd) = cwd {
            tab.cwds.insert(id, cwd);
        }
        if let Some(node) = tab.nodes.get(&focused).cloned() {
            tab.nodes.insert(id, node);
        }
        tab.pending.push(id);
        tab.focused = id;
        self.start_pending(index, cx);
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// Closes the focused pane; the tab with it when it was the last one.
    fn close_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        let Some(tab) = self.tabs.get_mut(index) else { return };
        let id = tab.focused;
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
            self.closed_panes.push(saved);
        }
        let Some(tab) = self.tabs.get_mut(index) else { return };
        tab.layout.remove(id);
        tab.panes.remove(&id);
        tab.pending.retain(|p| *p != id);
        tab.startup_due.remove(&id);
        tab.focused = tab.layout.first_leaf();
        self.focus_pane(window, cx);
        cx.notify();
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let mut tab = self.tabs.remove(index);
        let state = tab.state(cx);
        self.closed.push(SessionTab { profile: tab.profile, ssh: tab.ssh, db: tab.db, tab: state });
        if self.closed.len() > 20 {
            self.closed.remove(0);
        }
        if self.tabs.is_empty() {
            self.new_tab_in(None, cx);
        }
        let next = if index > 0 { index - 1 } else { 0 }.min(self.tabs.len() - 1);
        self.show(next, window, cx);
    }

    fn reopen_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.closed.pop() else { return };
        let profile = tab.profile.filter(|id| self.config.profiles.iter().any(|p| p.id == *id));
        let state = profile.and_then(|id| self.config.profiles.iter().find(|p| p.id == id)).map_or_else(|| tab.tab.clone(), |p| p.tab.clone());
        self.open_tab(&state, profile);
        if let Some(last) = self.tabs.last_mut() {
            last.ssh = tab.ssh;
            last.db = tab.db;
        }
        self.show(self.tabs.len() - 1, window, cx);
    }

    fn move_focus(&mut self, dir: Direction, window: &mut Window, cx: &mut Context<Self>) {
        let rects = self.pane_rects(cx);
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        if let Some(id) = crate::pane::neighbor(&rects, tab.focused, dir) {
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
    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        // A question asked: Enter answers yes, Escape no, nothing else goes through.
        if self.confirm.is_some() {
            match k.key.as_str() {
                "enter" => self.answer(true, window, cx),
                "escape" => self.answer(false, window, cx),
                _ => {}
            }
            cx.stop_propagation();
            return;
        }
        let s = self.config.settings.shortcuts.clone();
        let hit = |sc: &config::Shortcut| keys::matches(sc, k);
        let handled = if hit(&s.text_bigger) {
            self.text_by(1.0, cx);
            true
        } else if hit(&s.text_smaller) {
            self.text_by(-1.0, cx);
            true
        } else if hit(&s.text_reset) {
            self.text_by(0.0, cx);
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
            cx.quit();
        }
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
        let session = Session { tabs, active: self.active, closed: self.closed.clone(), closed_panes: self.closed_panes.clone(), window: self.saved_session.window, windows: self.saved_session.windows.clone() };
        if session != self.saved_session
            && let Some(path) = config::session_path()
        {
            match config::save(&path, &session) {
                Ok(()) => self.saved_session = session,
                Err(e) => self.errors.push(format!("{e:#}")),
            }
        }
        if self.config != self.saved_config
            && let Some(path) = config::config_path()
        {
            match config::save_config_file(&path, &self.config) {
                Ok(()) => self.saved_config = self.config.clone(),
                Err(e) => self.errors.push(format!("{e:#}")),
            }
        }
    }

    fn save_scrollbacks(&mut self, force: bool, cx: &gpui::App) {
        self.last_scrollback_save = Instant::now();
        if !self.config.settings.restore_scrollback {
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
    div().bg(g.panel).border_1().border_color(g.edge).shadow(vec![BoxShadow { color: hex(0x000000, if g.dark { 0.35 } else { 0.12 }), offset: point(px(0.), px(20.)), blur_radius: px(48.), spread_radius: px(0.) }])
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

fn pill(text: impl Into<SharedString>, fg: Hsla, bg: Hsla, edge: Hsla) -> gpui::Div {
    div().px(px(12.)).py(px(5.)).rounded_full().bg(bg).border_1().border_color(edge).text_size(px(12.)).text_color(fg).whitespace_nowrap().child(text.into())
}

fn stat(label: &'static str, value: String, g: &Glass) -> gpui::Div {
    div().flex().flex_col().child(div().text_size(px(10.)).text_color(g.muted).child(label)).child(div().font_family(super::pane::MONO).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(value))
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
    fn island(&self, g: &Glass, cx: &mut Context<Self>) -> impl IntoElement {
        let cards = self.tabs.iter().enumerate().map(|(i, tab)| {
            let active = i == self.active;
            let title = tab.title(cx);
            let panes = tab.layout.leaves().len();
            let sub = match (tab.ssh.is_some(), tab.db.is_some()) {
                (true, _) => "SSH".to_owned(),
                (_, true) => "Base de données".to_owned(),
                _ => tab.panes.get(&tab.focused).and_then(|p| p.update(cx, |p, _| p.term.live_program().map(str::to_owned))).unwrap_or_else(|| if panes > 1 { format!("{panes} panes") } else { "zsh".to_owned() }),
            };
            let dot = tab.color.map(colors::hsla).unwrap_or(g.muted);
            let card = div()
                .id(("tab", i))
                .flex()
                .items_center()
                .gap(px(10.))
                .p(px(11.))
                .rounded(px(16.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.show(i, window, cx)))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| {
                        this.close_tab(i, window, cx);
                    }),
                );
            let card = if active { card.bg(g.picked).border_1().border_color(g.edge) } else { card.hover(|s| s.bg(g.hover)) };
            card.child(div().size(px(9.)).flex_none().rounded_full().bg(dot))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .flex_1()
                        .child(div().text_size(px(14.)).font_weight(FontWeight::BOLD).whitespace_nowrap().overflow_hidden().text_ellipsis().child(title))
                        .child(div().text_size(px(12.)).text_color(g.muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(sub)),
                )
                .child(
                    div()
                        .id(("close", i))
                        .size(px(22.))
                        .flex_none()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(g.muted)
                        .text_size(px(12.))
                        .hover(|s| s.bg(g.hover))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(i, window, cx);
                        }))
                        .child("✕"),
                )
        });
        glass_panel(g)
            .w(px(ISLAND_W))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(14.))
            .rounded(px(26.))
            .child(div().flex().justify_end().h(px(30.)).child(div().font_family("Metal Mania").text_size(px(26.)).child("Ronnie")))
            .child(div().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(g.muted).pt(px(6.)).px(px(4.)).child("ONGLETS"))
            .child(div().id("tabs").flex().flex_col().gap(px(4.)).flex_1().min_h_0().overflow_y_scroll().children(cards))
            .child(
                div()
                    .id("new-tab")
                    .h(px(42.))
                    .flex_none()
                    .rounded(px(14.))
                    .border_1()
                    .border_dashed()
                    .border_color(g.edge)
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .hover(|s| s.bg(g.hover))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.new_tab(window, cx)))
                    .child("+  Nouveau terminal"),
            )
    }

    fn header(&self, g: &Glass, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tabs.get(self.active);
        let title = tab.map(|t| t.title(cx)).unwrap_or_default();
        let cwd = tab.and_then(|t| t.panes.get(&t.focused)).and_then(|p| p.read(cx).term.cwd()).map(|p| tidy_path(&p)).unwrap_or_default();
        let snap = self.sysmon.snapshot();
        let cpu = snap.cpu.back().copied().unwrap_or(0.0);
        let unread = self.errors.len();
        let mut capsule = glass_panel(g).h(px(44.)).rounded_full().flex().items_center().gap(px(14.)).pl(px(16.)).pr(px(6.)).child(stat("CPU", format!("{cpu:.0} %"), g)).child(stat("RAM", size_label(snap.ram_used), g));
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
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.notifs_open = !this.notifs_open;
                cx.notify();
            }))
            .child("🔔")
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
        capsule = capsule.child(bell).child(div().size(px(34.)).rounded_full().bg(g.hover).flex().items_center().justify_center().child("⚙"));
        div()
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
            .child(
                glass_panel(g)
                    .h(px(44.))
                    .w(px(240.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .pl(px(16.))
                    .pr(px(8.))
                    .text_color(g.muted)
                    .child(div().flex_1().child("Demande, commande…"))
                    .child(div().font_family(super::pane::MONO).text_size(px(12.)).px(px(10.)).py(px(4.)).rounded_full().bg(g.picked).text_color(g.text).child(if cfg!(target_os = "macos") { "⌘ K" } else { "Ctrl+Shift+K" })),
            )
            .child(capsule)
    }

    /// The panes of the tab shown, split as in its layout.
    fn panes(&mut self, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.tabs.get_mut(self.active) else { return div().into_any_element() };
        if let Some(z) = tab.zoomed_pane() {
            return self.pane_card(z, g, window, cx).into_any_element();
        }
        let layout = self.tabs[self.active].layout.clone_shape();
        self.node(&layout, g, window, cx)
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
                let part = |el: AnyElement, share: f32| {
                    div().flex_basis(relative(share)).flex_grow().flex_shrink().min_w_0().min_h_0().flex().child(el)
                };
                container
                    .child(part(first, *ratio))
                    .child(divider)
                    .child(part(second, 1.0 - *ratio))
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

    fn pane_card(&self, id: PaneId, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = &self.tabs[self.active];
        let focused = tab.focused == id;
        let name = tab.names.get(&id).cloned();
        let pane = tab.panes.get(&id).cloned();
        let title = name.or_else(|| pane.as_ref().and_then(|p| p.read(cx).term.title().map(str::to_owned))).unwrap_or_else(|| "Terminal".to_owned());
        let program = pane.as_ref().and_then(|p| p.update(cx, |p, _| p.term.live_program().map(str::to_owned)));
        let cwd = pane.as_ref().and_then(|p| p.read(cx).term.cwd()).map(|p| tidy_path(&p));
        let in_front = pane.as_ref().is_some_and(|p| p.read(cx).focus.is_focused(window));
        let card = div()
            .id(("pane", id as usize))
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .rounded(px(22.))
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
            );
        let card = if focused {
            card.border_color(with_alpha_hsla(g.accent, if in_front { 0.9 } else { 0.45 })).shadow(vec![
                BoxShadow { color: with_alpha_hsla(g.accent, 0.28), offset: point(px(0.), px(0.)), blur_radius: px(50.), spread_radius: px(0.) },
                BoxShadow { color: hex(0x000000, 0.35), offset: point(px(0.), px(24.)), blur_radius: px(50.), spread_radius: px(0.) },
            ])
        } else {
            card
        };
        card.child(
            div()
                .h(px(PANE_HEAD))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(16.))
                .child(div().size(px(8.)).flex_none().rounded_full().bg(if focused { g.accent } else { g.muted }))
                .child(div().font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().child(title))
                .when_some(program, |d, p| d.child(pill(p, g.text, g.hover, g.edge)))
                .child(div().flex_1())
                .when_some(cwd, |d, c| d.child(div().text_size(px(12.)).text_color(g.muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(c))),
        )
        .child(div().flex_1().min_h_0().children(pane))
        .relative()
        .children(self.search_box(id, cx))
    }

    fn dock(&self, g: &Glass, width: f32) -> impl IntoElement {
        let item = |id: &'static str, glyph: &'static str, active: bool| {
            let b = div().id(id).size(px(50.)).rounded(px(16.)).flex().items_center().justify_center().text_size(px(19.)).cursor_pointer().child(glyph);
            if active {
                b.bg(g.accent).text_color(g.on_accent).shadow(vec![BoxShadow { color: with_alpha_hsla(g.accent, 0.45), offset: point(px(0.), px(8.)), blur_radius: px(24.), spread_radius: px(0.) }])
            } else {
                b.bg(g.hover).text_color(g.text).hover(|s| s.bg(g.picked))
            }
        };
        glass_panel(g)
            .absolute()
            .bottom(px(16.))
            .left(px(width / 2.0 - 160.0))
            .flex()
            .items_center()
            .gap(px(6.))
            .p(px(8.))
            .rounded(px(26.))
            .child(item("d-term", "❯", true))
            .child(item("d-dev", "</>", false))
            .child(item("d-notes", "✎", false))
            .child(item("d-suivi", "◷", false))
            .child(item("d-music", "♫", false))
    }

    fn notifications(&self, g: &Glass) -> impl IntoElement {
        let items = if self.errors.is_empty() {
            vec![div().text_color(g.muted).child("Rien de neuf.")]
        } else {
            self.errors
                .iter()
                .map(|e| {
                    div()
                        .flex()
                        .gap(px(12.))
                        .p(px(12.))
                        .rounded(px(16.))
                        .bg(g.hover)
                        .child(div().size(px(30.)).flex_none().rounded(px(10.)).bg(hex(0xfb923c, 0.25)))
                        .child(div().flex_1().min_w_0().text_size(px(13.)).child(e.clone()))
                })
                .collect()
        };
        glass_panel(g)
            .bg(with_alpha_hsla(g.panel, 0.92))
            .absolute()
            .top(px(GAP + HEADER_H))
            .right(px(GAP))
            .w(px(380.))
            .p(px(14.))
            .rounded(px(24.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().text_size(px(16.)).font_weight(FontWeight::BOLD).pb(px(6.)).child("Notifications"))
            .children(items)
    }

    fn on_divider_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.divider else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.divider = None;
            return;
        }
        let pos = if drag.axis == Axis::Horizontal { f32::from(ev.position.x) } else { f32::from(ev.position.y) };
        let ratio = ((pos - drag.start) / drag.total).clamp(0.1, 0.9);
        if let Some(tab) = self.tabs.get_mut(self.active) {
            set_ratio(&mut tab.layout, drag.key, ratio);
            cx.notify();
        }
    }
}

fn with_alpha_hsla(c: Hsla, alpha: f32) -> Hsla {
    Hsla { a: alpha, ..c }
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
        let look = cx.global::<Look>().clone();
        let g = look.glass;
        let vp = window.viewport_size();
        let (w, h) = (f32::from(vp.width), f32::from(vp.height));
        // Panes of other tabs keep answering their programs, but needn't redraw the window.
        for (i, tab) in self.tabs.iter().enumerate() {
            for (id, pane) in &tab.panes {
                let visible = i == self.active && tab.zoomed.is_none_or(|(z, _)| z == *id);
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
            .font_family(".SystemUIFont")
            .text_size(px(14.))
            .text_color(g.text)
            .capture_key_down(cx.listener(Self::on_key))
            .on_mouse_move(cx.listener(Self::on_divider_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| {
                    this.divider = None;
                }),
            );
        for s in colors::wallpaper(&look.wallpaper, g.dark) {
            root = root.child(blob(w * s.x, h * s.y, s.radius, s.color, s.alpha));
        }
        let panes = self.panes(&g, window, cx);
        let body = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .gap(px(GAP))
            .pt(px(GAP))
            .px(px(GAP))
            .pb(px(DOCK_SPACE))
            .when(self.island_shown, |d| d.child(self.island(&g, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(GAP))
                    // Room for the window's buttons when the island is hidden.
                    .when(!self.island_shown && cfg!(target_os = "macos"), |d| d.pl(px(70.)))
                    .child(self.header(&g, cx))
                    .child(div().flex_1().min_h_0().flex().child(panes)),
            );
        root = root.child(body).child(self.dock(&g, w));
        if self.notifs_open {
            root = root.child(self.notifications(&g));
        }
        self.take_confirm(cx);
        root.children(self.confirm_box(cx))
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
