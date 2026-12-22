//! The island on the left: Local / SSH / Databases to pick, the profiles, hosts or connections of
//! the one picked (in their groups), the tabs open as cards, and a new terminal.

use ecolor::Color32;
use gpui::{ClickEvent, Context, Entity, FontWeight, MouseButton, MouseDownEvent, SharedString, Subscription, Window, div, prelude::*, px};
use uuid::Uuid;

use super::islanddrag::{DropAt, IslandDrag};
use super::panebar::{Entry, Menu, PaneAction};
use super::{Shell, Tab, glass_panel, with_alpha_hsla};
use crate::config::{Category, GroupKind};
use crate::pane::{Direction, Node};
use crate::ui::colors::{self, Glass};
use crate::ui::field::{Field, FieldEvent};

/// What is being renamed in the island.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Target {
    Tab(usize),
    /// A profile, in the list.
    Item(Uuid),
    Group(Uuid),
}

/// A tab, a profile or a group being renamed, in its place.
pub(super) struct TabRename {
    target: Target,
    field: Entity<Field>,
    error: Option<String>,
    _sub: Subscription,
    _blur: Subscription,
}

/// A row of the list: a group (its index in `config.groups`), an item in its group (nested: a database
/// under its SSH server), or a heading.
#[derive(Clone, Copy)]
enum Row {
    Group(usize),
    Item(Option<usize>, Uuid, bool),
    Heading(&'static str),
    /// An SSH server, heading its databases.
    Server(Uuid),
}

/// A database on this computer: reached directly, at localhost.
pub(super) fn local_db(c: &crate::config::DbConnection) -> bool {
    c.ssh.is_none() && matches!(c.host.trim().to_ascii_lowercase().as_str(), "localhost" | "127.0.0.1" | "::1" | "")
}

/// Where a tab is listed: under Servers (an SSH session, a database not on this computer), else Local.
pub(super) fn server_tab(config: &crate::config::Config, tab: &super::Tab) -> bool {
    tab.ssh.is_some() || tab.db.is_some_and(|id| config.databases.iter().find(|c| c.id == id).is_none_or(|c| !local_db(c)))
}

/// The island's rows for a section. Servers: the SSH servers, each followed by its databases, then the
/// databases reached directly; Local: the saved terminals, or (its « BDD » panel) the databases on
/// this computer.
fn island_rows(config: &crate::config::Config, servers: bool, local_dbs: bool, t: &'static crate::i18n::Strings) -> Vec<Row> {
    let db = |id: Uuid| config.databases.iter().find(|c| c.id == id);
    if !servers {
        return if local_dbs { rows(config, GroupKind::Databases, &|id| db(id).is_some_and(local_db)) } else { rows(config, GroupKind::Profiles, &|_| true) };
    }
    if !local_dbs {
        return rows(config, GroupKind::Ssh, &|_| true);
    }
    // The databases: under their server (in the servers' order), then those reached directly.
    let mut out = Vec::new();
    for row in rows(config, GroupKind::Ssh, &|_| true) {
        if let Row::Item(_, id, _) = row
            && config.databases.iter().any(|c| c.ssh == Some(id))
        {
            out.push(Row::Server(id));
            out.extend(config.databases.iter().filter(|c| c.ssh == Some(id)).map(|c| Row::Item(None, c.id, true)));
        }
    }
    let dbs = rows(config, GroupKind::Databases, &|id| db(id).is_some_and(|c| c.ssh.is_none() && !local_db(c)));
    // Databases on a server no longer saved: with those reached directly.
    let orphans: Vec<Row> = if servers { config.databases.iter().filter(|c| c.ssh.is_some_and(|h| !config.ssh.iter().any(|s| s.id == h))).map(|c| Row::Item(None, c.id, false)).collect() } else { Vec::new() };
    if !dbs.is_empty() || !orphans.is_empty() {
        out.push(Row::Heading(t.srv_db_direct));
        out.extend(dbs);
        out.extend(orphans);
    }
    out
}

/// The rows of one kind, as the egui sidebar lists them: those in no group first, then each group
/// (its items, then its sub-groups) unless folded.
/// `keep`: the items listed (a group with none of them, nor in its sub-groups, is left out).
fn rows(config: &crate::config::Config, kind: GroupKind, keep: &dyn Fn(Uuid) -> bool) -> Vec<Row> {
    fn holds(config: &crate::config::Config, kind: GroupKind, id: Uuid, keep: &dyn Fn(Uuid) -> bool, depth: usize) -> bool {
        depth <= config.groups.len()
            && config.groups.iter().filter(|g| g.id == id || g.parent == Some(id)).any(|g| if g.id == id { g.items.iter().any(|i| config.item_kind(*i) == Some(kind) && keep(*i)) } else { holds(config, kind, g.id, keep, depth + 1) })
    }
    fn push(config: &crate::config::Config, kind: GroupKind, keep: &dyn Fn(Uuid) -> bool, parent: Option<Uuid>, depth: usize, rows: &mut Vec<Row>) {
        if depth > config.groups.len() {
            return;
        }
        for (gi, g) in config.groups.iter().enumerate().filter(|(_, g)| g.kind() == kind && g.parent == parent) {
            // Groups of databases: only those holding some listed here; others always (to drop in).
            if kind == GroupKind::Databases && !holds(config, kind, g.id, keep, 0) {
                continue;
            }
            rows.push(Row::Group(gi));
            if !g.collapsed {
                rows.extend(g.items.iter().filter(|id| config.item_kind(**id) == Some(kind) && keep(**id)).map(|id| Row::Item(Some(gi), *id, false)));
                push(config, kind, keep, Some(g.id), depth + 1, rows);
            }
        }
    }
    let mut out: Vec<Row> = config.ungrouped.iter().filter(|id| config.item_kind(**id) == Some(kind) && keep(**id)).map(|id| Row::Item(None, *id, false)).collect();
    push(config, kind, keep, None, 0, &mut out);
    out
}

impl Shell {
    /// The databases listed (Local's « BDD » panel, or Servers').
    pub(super) fn showing_dbs(&self) -> bool {
        match self.kind() {
            GroupKind::Ssh => self.servers_dbs,
            _ => self.panel == super::tree::Panel::Bases,
        }
    }

    /// Under Servers: its terminals (the SSH servers) or its databases.
    fn servers_switch(&self, g: &Glass, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.config.settings.language.strings();
        let seg = |id: &'static str, glyph: &'static str, label: &'static str, dbs: bool| {
            let on = self.servers_dbs == dbs;
            div()
                .id(id)
                .when(on, |d| d.flex_1().px(px(10.)))
                .when(!on, |d| d.w(px(36.)).flex_none().tooltip(super::tree::tooltip(label)))
                .h(px(26.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(5.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .when(on, |d| d.bg(g.picked).text_color(g.text))
                .when(!on, |d| d.text_color(g.muted).hover(|s| s.bg(g.hover).text_color(g.text)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.servers_dbs = dbs;
                    cx.notify();
                }))
                .child(crate::ui::icons::icon(glyph, 14., if on { g.accent } else { g.muted }))
                .when(on, |d| d.child(label))
        };
        div().flex().gap(px(4.)).child(seg("srv-panel-terms", "list", t.cat_local, false)).child(seg("srv-panel-db", "database", "BDD", true))
    }

    /// The section's kind: Servers (SSH, and the databases with them), else Local.
    fn kind(&self) -> GroupKind {
        match self.config.settings.sidebar_category {
            Category::Ssh | Category::Db => GroupKind::Ssh,
            _ => GroupKind::Profiles,
        }
    }

    /// Opens a profile (its tab), an SSH host (connects) or a database (its tab), or shows its tab
    /// when already open.
    pub(super) fn open_item(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        self.island_picker = None;
        // A database: its section's « BDD » panel shown, where it is listed.
        if let Some(c) = self.config.databases.iter().find(|c| c.id == id) {
            if local_db(c) {
                self.config.settings.sidebar_category = Category::Local;
                self.panel = super::tree::Panel::Bases;
            } else {
                self.config.settings.sidebar_category = Category::Ssh;
                self.servers_dbs = true;
            }
        }
        if let Some(index) = self.tabs.iter().position(|t| t.profile == Some(id) || t.ssh == Some(id) || t.db == Some(id)) {
            self.show(index, window, cx);
            return;
        }
        if let Some(p) = self.config.profiles.iter().find(|p| p.id == id) {
            let state = p.tab.clone();
            self.open_tab(&state, Some(id), cx);
        } else if let Some(host) = self.config.ssh.iter().find(|h| h.id == id) {
            let (name, color) = (host.name.clone(), host.color);
            let pane = crate::ui::new_pane_id(cx);
            let mut tab = Tab::new(Node::Leaf(pane));
            tab.pending = vec![pane];
            tab.ssh = Some(id);
            tab.name = Some(name);
            tab.color = color;
            self.tabs.push(tab);
        } else if let Some(conn) = self.config.databases.iter().find(|c| c.id == id) {
            // Its view, its terminal one key away.
            let (name, color) = (conn.name.clone(), conn.color);
            let pane = crate::ui::new_pane_id(cx);
            let mut tab = Tab::new(Node::Leaf(pane));
            tab.pending = vec![pane];
            tab.db = Some(id);
            tab.name = Some(name);
            tab.color = color;
            tab.show_files = true;
            self.tabs.push(tab);
        } else {
            return;
        }
        self.show(self.tabs.len() - 1, window, cx);
    }

    /// What the island's menus do.
    pub(super) fn island_action(&mut self, action: PaneAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.item_action(&action, window, cx) {
            return;
        }
        match action {
            PaneAction::Tree(a) => self.tree_action(a, window, cx),
            PaneAction::DocEdit(op) => self.doc_edit(op, window, cx),
            PaneAction::Files(act) => self.files_action(act, window, cx),
            PaneAction::Db(act) => self.db_action(act, window, cx),
            PaneAction::Notes(act) => self.notes_action(act, window, cx),
            PaneAction::Track(act) => self.track_act(act, window, cx),
            PaneAction::Proj(act) => self.proj_act(act, window, cx),
            PaneAction::Import(act) => self.import_act(act, window, cx),
            PaneAction::ToggleFiles(i, show) => self.toggle_files(i, show, window, cx),
            PaneAction::OpenItem(id) => self.open_item(id, window, cx),
            PaneAction::ShowTabAt(i) => self.show(i, window, cx),
            PaneAction::CloseTab(i) => self.request_close(super::Closing::Tab(i), window, cx),
            PaneAction::TabNewWindow(i) => self.tab_to_new_window(i, window, cx),
            PaneAction::PageNewWindow(page) => self.page_to_new_window(page, cx),
            PaneAction::FilesNewWindow(i) => self.files_to_new_window(i, cx),
            PaneAction::ItemNewWindow(id) => self.item_to_new_window(id, window, cx),
            PaneAction::SplitTab(i, side) => {
                self.show(i, window, cx);
                self.split(side, window, cx);
            }
            PaneAction::TabColor(i, color) => {
                if let Some(tab) = self.tabs.get_mut(i) {
                    tab.color = color;
                    if let Some(host) = tab.ssh.and_then(|id| self.config.ssh.iter_mut().find(|h| h.id == id)) {
                        host.color = color;
                    }
                    if let Some(p) = tab.profile.and_then(|id| self.config.profiles.iter_mut().find(|p| p.id == id)) {
                        p.tab.color = color;
                    }
                }
            }
            PaneAction::ItemColor(id, color) => {
                if let Some(p) = self.config.profiles.iter_mut().find(|p| p.id == id) {
                    p.tab.color = color;
                }
                if let Some(h) = self.config.ssh.iter_mut().find(|h| h.id == id) {
                    h.color = color;
                }
                if let Some(c) = self.config.databases.iter_mut().find(|c| c.id == id) {
                    c.color = color;
                }
                for tab in self.tabs.iter_mut().filter(|t| t.profile == Some(id) || t.ssh == Some(id) || t.db == Some(id)) {
                    tab.color = color;
                }
            }
            PaneAction::RenameTab(i) => self.start_tab_rename(i, window, cx),
            PaneAction::ToggleGroup(id) => {
                if let Some(g) = self.config.groups.iter_mut().find(|g| g.id == id) {
                    g.collapsed = !g.collapsed;
                }
            }
            // SSH: its home, every server at a glance (the sessions open stay in the island).
            PaneAction::Category(Category::Ssh) => {
                self.config.settings.sidebar_category = Category::Ssh;
                self.open_servers(window, cx);
            }
            PaneAction::Category(c) => {
                self.config.settings.sidebar_category = c;
                self.page = None;
                // The main view follows: the tab of that kind last shown (a connection, a session, a
                // terminal); none open, it stays as it is.
                let config = &self.config;
                let of_kind = |t: &super::Tab| !server_tab(config, t);
                if !self.tabs.get(self.active).is_some_and(of_kind)
                    && let Some(i) = self.tabs.iter().enumerate().filter(|(_, t)| of_kind(t)).max_by_key(|(i, t)| (t.seen, *i)).map(|(i, _)| i)
                {
                    self.show(i, window, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn colors_entry(current: Option<Color32>, make: impl Fn(Option<Color32>) -> PaneAction) -> Vec<Entry> {
        let mut out = vec![Entry::Colors(crate::theme::TAB_COLORS.iter().map(|c| (*c, current == Some(*c), make(Some(*c)))).collect())];
        if current.is_some() {
            out.push(Entry::item_owned(String::new(), make(None)));
        }
        out
    }

    fn open_tab_menu(&mut self, i: usize, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(i) else { return };
        let t = self.config.settings.language.strings();
        let mut entries = Vec::new();
        // An SSH tab: its server's settings first.
        if let Some(host) = tab.ssh.filter(|h| self.config.ssh.iter().any(|x| x.id == *h)) {
            entries.push(Entry::item_owned(t.edit_server.into(), PaneAction::EditItem(host)));
        }
        entries.extend([
            Entry::item_owned(t.rename.into(), PaneAction::RenameTab(i)),
            Entry::item_owned(t.split_right.into(), PaneAction::SplitTab(i, Direction::Right)),
            Entry::item_owned(t.split_down.into(), PaneAction::SplitTab(i, Direction::Down)),
            Entry::Separator,
            Entry::Note(t.color.into()),
        ]);
        let mut colors = Self::colors_entry(tab.color, move |c| PaneAction::TabColor(i, c));
        if let Some(Entry::Item { label, .. }) = colors.get_mut(1) {
            *label = t.remove_color.into();
        }
        entries.extend(colors);
        entries.push(Entry::Separator);
        entries.push(Entry::item_owned(t.new_window_move.into(), PaneAction::TabNewWindow(i)));
        entries.push(Entry::item_owned(t.close.into(), PaneAction::CloseTab(i)));
        self.menu = Some(Menu::new(at, entries));
        cx.notify();
    }

    pub(super) fn open_item_menu(&mut self, id: Uuid, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let color = self.config.profiles.iter().find(|p| p.id == id).and_then(|p| p.tab.color).or_else(|| self.config.ssh.iter().find(|h| h.id == id).and_then(|h| h.color)).or_else(|| self.config.databases.iter().find(|c| c.id == id).and_then(|c| c.color));
        let open = self.tabs.iter().position(|tab| tab.profile == Some(id) || tab.ssh == Some(id) || tab.db == Some(id));
        let mut entries = self.item_entries(id);
        entries.push(Entry::item_owned(t.new_window_open.into(), PaneAction::ItemNewWindow(id)));
        entries.push(Entry::Separator);
        entries.push(Entry::Note(t.color.into()));
        let mut colors = Self::colors_entry(color, move |c| PaneAction::ItemColor(id, c));
        if let Some(Entry::Item { label, .. }) = colors.get_mut(1) {
            *label = t.remove_color.into();
        }
        entries.extend(colors);
        let end = self.item_entries_end(id);
        if open.is_some() || !end.is_empty() {
            entries.push(Entry::Separator);
        }
        if let Some(i) = open {
            entries.push(Entry::item_owned(t.close.into(), PaneAction::CloseTab(i)));
        }
        entries.extend(end);
        self.menu = Some(Menu::new(at, entries));
        cx.notify();
    }

    fn start_tab_rename(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(i) else { return };
        let current = tab.title(cx);
        self.start_island_rename(Target::Tab(i), current, window, cx);
    }

    pub(super) fn start_island_rename(&mut self, target: Target, current: String, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| {
            let mut f = Field::new("", cx);
            f.set_text(current, cx);
            f
        });
        let sub = cx.subscribe_in(&field, window, move |this, field, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Submit { .. } => {
                let name = field.read(cx).text().trim().to_owned();
                match this.finish_rename(target, name, cx) {
                    Ok(()) => {
                        this.tab_rename = None;
                        this.focus_pane(window, cx);
                    }
                    Err(e) => {
                        if let Some(r) = this.tab_rename.as_mut() {
                            r.error = Some(e.to_owned());
                        }
                    }
                }
                cx.notify();
            }
            FieldEvent::Cancel => {
                this.tab_rename = None;
                this.focus_pane(window, cx);
                cx.notify();
            }
            _ => {}
        });
        let focus = field.read(cx).focus.clone();
        window.focus(&focus);
        // A click elsewhere ends it too: the name kept when it can be, else the old one.
        let id = field.entity_id();
        let blur = cx.on_blur(&focus, window, move |this, _, cx| {
            if this.tab_rename.as_ref().is_some_and(|r| r.field.entity_id() == id) {
                let r = this.tab_rename.take().expect("checked");
                let name = r.field.read(cx).text().trim().to_owned();
                let _ = this.finish_rename(r.target, name, cx);
                cx.notify();
            }
        });
        self.tab_rename = Some(TabRename { target, field, error: None, _sub: sub, _blur: blur });
        cx.notify();
    }

    /// True while `target` is being renamed: a click in its field stays there.
    fn renaming(&self, target: Target) -> bool {
        self.tab_rename.as_ref().is_some_and(|r| r.target == target)
    }

    /// The new name given; Err: why it is refused (the field stays).
    fn finish_rename(&mut self, target: Target, name: String, cx: &gpui::App) -> Result<(), &'static str> {
        let t = self.config.settings.language.strings();
        match target {
            Target::Tab(i) => {
                let Some(tab) = self.tabs.get(i) else { return Ok(()) };
                // Two profiles can't share a name.
                let taken = tab.ssh.is_none() && !name.is_empty() && self.config.profiles.iter().any(|p| Some(p.id) != tab.profile && p.tab.name.as_deref() == Some(name.as_str()));
                if taken {
                    return Err(t.name_taken);
                }
                let tab = &mut self.tabs[i];
                tab.name = (!name.is_empty()).then_some(name.clone());
                if let Some(host) = tab.ssh.and_then(|id| self.config.ssh.iter_mut().find(|h| h.id == id)) {
                    if !name.is_empty() {
                        host.name = name;
                    }
                } else if let Some(p) = tab.profile.and_then(|id| self.config.profiles.iter_mut().find(|p| p.id == id)) {
                    p.tab.name = tab.name.clone();
                } else if tab.name.is_some() && tab.db.is_none() {
                    // Naming a tab means it's worth keeping: it becomes a profile right away.
                    self.save_as_profile(i, cx);
                }
                Ok(())
            }
            Target::Item(id) => self.rename_profile(id, &name),
            Target::Group(id) => {
                if let Some(g) = self.config.groups.iter_mut().find(|g| g.id == id).filter(|_| !name.is_empty()) {
                    g.name = name;
                }
                Ok(())
            }
        }
    }

    /// The rename field of `target`, framed, with why a name was refused.
    fn rename_field(&self, target: Target, g: &Glass) -> Option<gpui::Div> {
        let r = self.tab_rename.as_ref().filter(|r| r.target == target)?;
        Some(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .flex_1()
                .gap(px(3.))
                .child(div().px(px(8.)).py(px(3.)).rounded(px(8.)).bg(g.hover).border_1().border_color(if r.error.is_some() { crate::ui::colors::danger() } else { g.accent }).text_size(px(13.)).child(r.field.clone()))
                .when_some(r.error.clone(), |d, e| d.child(div().text_size(px(11.)).text_color(crate::ui::colors::danger()).child(e))),
        )
    }

    /// The segmented control: Local, SSH, Databases.
    fn segments(&self, g: &Glass, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.config.settings.language.strings();
        // Lit only on its own page: on another (Music, Suivi...) none is.
        let picked = match (self.page, self.config.settings.sidebar_category) {
            (Some(super::Page::Servers), _) => Some(Category::Ssh),
            (Some(_), _) => None,
            (None, Category::Db) => Some(Category::Ssh),
            (None, c) => Some(c),
        };
        let seg = |id: &'static str, label: &'static str, category: Category| {
            let on = picked == Some(category);
            div()
                .id(id)
                .flex_1()
                .h(px(if g.obsidian { 34. } else { 30. }))
                .when(!g.obsidian, |d| d.rounded_full())
                .when(g.obsidian, |d| d.relative().rounded(px(7.)))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .when(on && !g.obsidian, |d| d.bg(g.accent).text_color(g.on_accent))
                .when(on && g.obsidian, |d| super::obsidian::raise(d, g.accent))
                .when(!on, |d| d.text_color(g.muted).hover(|s| s.bg(g.hover).text_color(g.text)))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.island_action(PaneAction::Category(category), window, cx)))
                .child(label)
        };
        // SSH and BDD leave when turned off (Settings › Appearance).
        let hidden = &self.config.settings.hidden_categories;
        if g.obsidian { super::obsidian::sunk() } else { div().rounded_full().bg(g.hover).border_1().border_color(g.edge) }
            .flex()
            .gap(px(2.))
            .p(px(if g.obsidian { 4. } else { 3. }))
            .child(seg("seg-local", "Local", Category::Local))
            .when(!hidden.contains(&Category::Ssh), |d| d.child(seg("seg-ssh", t.srv_title, Category::Ssh)))
    }

    /// The profiles, hosts or connections of the kind picked.
    /// `fill`: alone in the island (no tabs under it), it takes all the room.
    fn items(&self, g: &Glass, fill: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.config.settings.language.strings();
        let kind = self.kind();
        let local_dbs = self.showing_dbs();
        let list = island_rows(&self.config, kind == GroupKind::Ssh, local_dbs, t);
        let empty = list.is_empty();
        let order: std::rc::Rc<Vec<Uuid>> = std::rc::Rc::new(list.iter().filter_map(|r| if let Row::Item(_, id, _) = r { Some(*id) } else { None }).collect());
        let accent = g.accent;
        let line = move |s: gpui::StyleRefinement| s.border_t_2().border_color(accent);
        let rows: Vec<_> = list.into_iter().enumerate().map(|(k, row)| match row {
            Row::Server(host) => {
                let (name, color) = self.config.ssh.iter().find(|h| h.id == host).map(|h| (h.name.clone(), h.color)).unwrap_or_default();
                let gid = SharedString::from(format!("srv-row-{k}"));
                div()
                    .id(("srv-row", k))
                    .group(gid.clone())
                    .pt(px(8.))
                    .pb(px(2.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(crate::ui::icons::icon("terminal", 12., color.map(colors::hsla).unwrap_or(g.muted)))
                    .child(div().flex_1().min_w_0().text_size(px(11.5)).font_weight(FontWeight::BOLD).text_color(g.muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(name.to_uppercase()))
                    // Another access on it (another user, another database).
                    .child(
                        div()
                            .opacity(0.)
                            .group_hover(gid, |s| s.opacity(1.))
                            .child(small_button(g, "srv-row-add", "plus").tooltip(super::tree::tooltip(t.srv_db_add)).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.new_db_on(host, window, cx)))),
                    )
                    .into_any_element()
            }
            Row::Heading(label) => div().pt(px(10.)).pb(px(2.)).px(px(6.)).flex().items_center().gap(px(6.)).child(crate::ui::icons::icon("database", 11., g.muted)).child(div().text_size(px(10.5)).font_weight(FontWeight::BOLD).text_color(g.muted).child(label.to_uppercase())).child(div().flex_1().h(px(1.)).bg(g.edge)).into_any_element(),
            Row::Group(gi) => {
                let group = &self.config.groups[gi];
                let id = group.id;
                let depth = self.config.group_depth(id) as f32;
                let name = group.name.clone();
                div()
                    .id(("grp", k))
                    .relative()
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .on_drag(IslandDrag::Group(id, name), |d, _, _, cx| d.chip(cx))
                    .drag_over::<IslandDrag>(move |s, d, _, _| match d {
                        IslandDrag::Items(..) | IslandDrag::Group(..) => s.border_1().border_color(accent).bg(with_alpha_hsla(accent, 0.12)),
                        IslandDrag::Tab(..) => s,
                    })
                    .on_drop(cx.listener(move |this, d: &IslandDrag, _, cx| this.island_drop(d, DropAt::GroupInside(id), cx)))
                    // Its top: before it.
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(7.))
                            .drag_over::<IslandDrag>(move |s, d, _, _| if matches!(d, IslandDrag::Group(..)) { line(s) } else { s })
                            .on_drop(cx.listener(move |this, d: &IslandDrag, _, cx| this.island_drop(d, DropAt::GroupTop(id), cx))),
                    )
                    .h(px(26.))
                    .pl(px(6. + depth * 12.))
                    .pr(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(8.))
                    .text_size(px(11.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(g.muted)
                    .cursor_pointer()
                    .hover(|s| s.bg(g.hover))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        if this.renaming(Target::Group(id)) {
                            return;
                        }
                        if ev.click_count() >= 2 {
                            this.island_action(PaneAction::RenameGroup(id), window, cx);
                        } else {
                            this.island_action(PaneAction::ToggleGroup(id), window, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            this.open_group_menu(id, ev.position, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(crate::ui::icons::icon(if group.collapsed { "chevron-right" } else { "chevron-down" }, 13., g.muted))
                    .child(match self.rename_field(Target::Group(id), g) {
                        Some(field) => field.into_any_element(),
                        None => div().child(group.name.to_uppercase()).into_any_element(),
                    })
                    .into_any_element()
            }
            Row::Item(group, id, nested) => {
                let depth = group.map_or(0.0, |gi| self.config.group_depth(self.config.groups[gi].id) as f32 + 1.0) + if nested { 1.5 } else { 0.0 };
                let is_db = self.config.databases.iter().any(|c| c.id == id);
                let (name, color, hint) = if let Some(p) = self.config.profiles.iter().find(|p| p.id == id) {
                    (p.name(t.untitled).to_owned(), p.tab.color, format!("{} {}", p.tab.layout.panes(), t.layout_panes))
                } else if let Some(h) = self.config.ssh.iter().find(|h| h.id == id) {
                    (h.name.clone(), h.color, h.address())
                } else if let Some(c) = self.config.databases.iter().find(|c| c.id == id) {
                    // Under its server: who it logs in as, and its database (the address says nothing more).
                    let hint = if nested {
                        match &c.database {
                            Some(db) => format!("{}  ·  {db}", c.user),
                            None => c.user.clone(),
                        }
                    } else {
                        c.address()
                    };
                    (c.name.clone(), c.color, hint)
                } else {
                    (String::new(), None, String::new())
                };
                let open = self.tabs.iter().position(|tab| tab.profile == Some(id) || tab.ssh == Some(id) || tab.db == Some(id));
                let active = open == Some(self.active);
                let picked = self.selected_items.contains(&id);
                let group_id = group.map(|gi| self.config.groups[gi].id);
                let dragged = IslandDrag::Items(self.dragged_items(id, &order), name.clone());
                let order = order.clone();
                div()
                    .id(("item", k))
                    .border_t_2()
                    .border_color(gpui::transparent_black())
                    .on_drag(dragged, |d, _, _, cx| d.chip(cx))
                    .drag_over::<IslandDrag>(move |s, d, _, _| if matches!(d, IslandDrag::Items(..)) { line(s) } else { s })
                    .on_drop(cx.listener(move |this, d: &IslandDrag, _, cx| this.island_drop(d, DropAt::BeforeItem(group_id, id), cx)))
                    .when(picked, |d| d.bg(with_alpha_hsla(accent, 0.16)))
                    .h(px(if nested { 36. } else { 40. }))
                    .pl(px(8. + depth * 12.))
                    .pr(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(12.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(g.picked))
                    .hover(|s| s.bg(g.hover))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        if this.renaming(Target::Item(id)) {
                            return;
                        }
                        // ⌘ / ⇧: picked with others, to move them together.
                        if this.pick_item(id, ev.modifiers(), &order) {
                            cx.notify();
                            return;
                        }
                        // A connection: its editor on a double click (opened on the first).
                        if ev.click_count() >= 2 && this.config.databases.iter().any(|c| c.id == id) {
                            this.edit_db(Some(id), window, cx);
                            return;
                        }
                        this.open_item(id, window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            this.open_item_menu(id, ev.position, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .size(px(24.))
                            .flex_none()
                            .rounded(px(8.))
                            .bg(with_alpha_hsla(color.map(colors::hsla).unwrap_or(g.muted), 0.25))
                            .border_1()
                            .border_color(with_alpha_hsla(color.map(colors::hsla).unwrap_or(g.muted), 0.6))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.))
                            .font_weight(FontWeight::BOLD)
                            .when(nested, |d| d.size(px(20.)).rounded(px(6.)))
                            .map(|d| if is_db { d.child(crate::ui::icons::icon("database", if nested { 11. } else { 13. }, g.text)) } else { d.child(name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()) }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(match self.rename_field(Target::Item(id), g) {
                                Some(field) => field.into_any_element(),
                                None => div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().overflow_hidden().text_ellipsis().child(name).into_any_element(),
                            })
                            .child(div().text_size(px(11.)).text_color(g.muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(hint)),
                    )
                    .when(open.is_some(), |d| d.child(div().size(px(7.)).flex_none().rounded_full().bg(g.accent)))
                    .into_any_element()
            }
        }).collect();
        let hint = match kind {
            GroupKind::Ssh => t.no_profiles,
            _ => "",
        };
        // Below the rows: out of groups, at the end.
        let end = div()
            .id("items-end")
            .flex_1()
            .min_h(px(10.))
            .border_t_2()
            .border_color(gpui::transparent_black())
            .drag_over::<IslandDrag>(move |s, d, _, _| if matches!(d, IslandDrag::Tab(..)) { s } else { line(s) })
            .on_drop(cx.listener(|this, d: &IslandDrag, _, cx| this.island_drop(d, DropAt::End, cx)));
        // No connection yet, a server on this computer: offered.
        static LOCAL_DB: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let local = (local_dbs && kind == GroupKind::Profiles && !self.config.databases.iter().any(local_db) && *LOCAL_DB.get_or_init(crate::db::local_server)).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .p(px(10.))
                .rounded(px(12.))
                .bg(with_alpha_hsla(accent, 0.08))
                .border_1()
                .border_color(with_alpha_hsla(accent, 0.35))
                .child(crate::ui::icons::icon("database", 14., accent))
                .child(div().flex_1().min_w_0().text_size(px(12.)).child(t.db_local_found))
                .child(
                    div()
                        .id("db-local-add")
                        .px(px(10.))
                        .py(px(3.))
                        .rounded(px(6.))
                        .bg(accent)
                        .text_color(g.on_accent)
                        .text_size(px(12.))
                        .cursor_pointer()
                        .child(t.db_add)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.island_action(PaneAction::AddLocalDb, window, cx))),
                )
        });
        div().id("items").flex().flex_col().gap(px(2.)).map(|d| if fill { d.flex_1().min_h_0() } else { d.max_h(relative_h(0.38)) }).overflow_y_scroll().children(local).children(rows).when(empty && !hint.is_empty(), |d| d.child(div().px(px(6.)).py(px(4.)).text_size(px(12.)).text_color(g.muted).child(hint))).child(end)
    }

    pub(super) fn island(&self, g: &Glass, files: Option<gpui::AnyElement>, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.config.settings.language.strings();
        // Each view its own tabs: the terminals under Local, the SSH sessions under SSH, none under
        // Databases (a connection open shows by its dot).
        let kind = self.kind();
        // Terminals only: a database open shows by its dot, in the « BDD » panel.
        let shown = |tab: &super::Tab| tab.db.is_none() && (kind == GroupKind::Ssh) == server_tab(&self.config, tab);
        let cards = self.tabs.iter().enumerate().filter(|(_, tab)| shown(tab)).map(|(i, tab)| {
            let active = i == self.active;
            let title = tab.title(cx);
            let panes = tab.layout.leaves().len();
            let sub = match (tab.ssh.is_some(), tab.db.is_some()) {
                (true, _) => tab.ssh.and_then(|id| self.config.ssh.iter().find(|h| h.id == id)).map(|h| h.address()).unwrap_or_else(|| "SSH".into()),
                (_, true) => t.db_section.to_owned(),
                _ => tab.panes.get(&tab.focused).and_then(|p| p.update(cx, |p, _| p.term.live_program().map(str::to_owned))).unwrap_or_else(|| if panes > 1 { format!("{panes} {}", t.layout_panes) } else { "zsh".to_owned() }),
            };
            let dot = tab.color.map(colors::hsla).unwrap_or(g.muted);
            let renaming = self.rename_field(Target::Tab(i), g);
            let accent = g.accent;
            let card = div()
                .id(("tab", i))
                .border_t_2()
                .border_color(gpui::transparent_black())
                .on_drag(IslandDrag::Tab(i, title.to_string()), |d, _, _, cx| d.chip(cx))
                .drag_over::<IslandDrag>(move |s, d, _, _| if matches!(d, IslandDrag::Tab(..)) { s.border_t_2().border_color(accent) } else { s })
                .on_drop(cx.listener(move |this, d: &IslandDrag, _, cx| this.island_drop(d, DropAt::BeforeTab(i), cx)))
                .flex()
                .items_center()
                .gap(px(10.))
                .p(px(11.))
                .rounded(px(if g.obsidian { 9. } else { 16. }))
                .cursor_pointer()
                .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    if this.renaming(Target::Tab(i)) {
                        return;
                    }
                    if ev.click_count() >= 2 {
                        this.start_tab_rename(i, window, cx);
                    } else {
                        this.show(i, window, cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| {
                        this.request_close(super::Closing::Tab(i), window, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        this.open_tab_menu(i, ev.position, cx);
                        cx.stop_propagation();
                    }),
                );
            let card = if active && g.obsidian { super::obsidian::raise(card.relative().border_0(), g.accent) } else if active { card.bg(g.picked).border_1().border_color(g.edge) } else { card.hover(|s| s.bg(g.hover)) };
            let text = match renaming {
                Some(field) => field,
                None => div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .flex_1()
                    .child(div().text_size(px(14.)).font_weight(FontWeight::BOLD).whitespace_nowrap().overflow_hidden().text_ellipsis().child(title))
                    .child(match &tab.done {
                        Some((ok, summary)) => div().text_size(px(12.)).text_color(if *ok { crate::ui::colors::success() } else { crate::ui::colors::danger() }).whitespace_nowrap().overflow_hidden().text_ellipsis().child(summary.clone()),
                        None => div().text_size(px(12.)).text_color(g.muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(sub),
                    }),
            };
            card.child(if g.obsidian { super::obsidian::dot(9., dot, active) } else { div().size(px(9.)).flex_none().rounded_full().bg(dot) }).child(text).child(
                div()
                    .id(("close", i))
                    .size(px(22.))
                    .flex_none()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(g.hover))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.request_close(super::Closing::Tab(i), window, cx);
                    }))
                    .child(crate::ui::icons::icon("x", 13., g.muted)),
            )
        }).collect::<Vec<_>>();
        let cards_empty = cards.is_empty();
        // Under SSH, the button opens a saved server; under Local, a new terminal.
        let ssh_view = kind == GroupKind::Ssh && files.is_none() && matches!(self.page, None | Some(super::Page::Servers));
        let new_tab = SharedString::from(format!("+  {}", if ssh_view { t.island_open_ssh } else { t.new_tab }));
        // Obsidienne: no panel, straight on the background.
        super::bare_panel(g)
            .w(px(self.island_w()))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(14.))
            .rounded(px(26.))
            // The name on the line of the window's buttons (red, yellow, green), Metal Mania's letters sitting
            // low in their line.
            // On Windows, it takes the window along (see `Shell::window_drag`).
            .child(div().id("island-name").map(|d| self.window_drag(d)).flex().justify_center().items_center().h(px(if g.obsidian { 44. } else { 30. })).mt(px(-11.)).map(|d| if g.obsidian { d.child(super::obsidian::logo(g.accent).left(px(self.name_middle() - super::GAP - self.island_w() / 2.))) } else { d.child(div().font_family("Metal Mania").text_size(px(26.)).line_height(px(30.)).child("Ronnie")) }))
            .child(self.segments(g, cx))
            .when(self.kind() == GroupKind::Profiles, |d| d.child(self.panel_switch(g, cx)))
            .when(self.kind() == GroupKind::Ssh, |d| d.child(self.servers_switch(g, cx)))
            .map(|d| match files {
                // The notes shown: their folders.
                _ if self.page == Some(super::Page::Notes) => d.child(self.notes_island(g, cx)),
                _ if self.page == Some(super::Page::Track) => d.child(self.track_island(g, cx)),
                _ if self.page == Some(super::Page::Music) => d.child(self.music_island(g, cx)),
                _ if self.page == Some(super::Page::Dev) => d.child(self.dev_island(g, cx)),
                _ if self.page == Some(super::Page::Projects) => d.child(self.projects_island(g, cx)),
                // The files of the tab shown (or its git changes), in place of the list and the tabs.
                Some(files) => d.child(files),
                None if self.showing_dbs() => d.child(self.db_list_heading(g, cx)).child(self.items(g, true, cx)),
                None => d
                    .child(self.tabs_heading(g, cx))
                    .when(cards_empty && kind == GroupKind::Ssh, |d| d.child(div().px(px(6.)).py(px(4.)).text_size(px(12.)).text_color(g.muted).child(t.island_no_ssh_open)))
                    .child(
                        div().id("tabs").flex().flex_col().gap(px(4.)).flex_1().min_h_0().overflow_y_scroll().children(cards).child(
                            // Below the cards: to the end.
                            div()
                                .id("tabs-end")
                                .flex_1()
                                .min_h(px(16.))
                                .border_t_2()
                                .border_color(gpui::transparent_black())
                                .drag_over::<IslandDrag>({
                                    let accent = g.accent;
                                    move |s, d, _, _| if matches!(d, IslandDrag::Tab(..)) { s.border_t_2().border_color(accent) } else { s }
                                })
                                .on_drop(cx.listener(|this, d: &IslandDrag, _, cx| this.island_drop(d, DropAt::End, cx))),
                        ),
                    ),
            })
            .children(self.music_picker(g, cx))
            .children(self.music_cast_menu(g, cx))
            .children(self.music_queue(g, cx))
            .children(self.music_lyrics(g, cx))
            .child(
                div()
                    .id("new-tab")
                    .h(px(42.))
                    .flex_none()
                    .rounded(px(if g.obsidian { 9. } else { 14. }))
                    .when(!g.obsidian, |d| d.border_1().border_dashed().border_color(g.edge))
                    .when(g.obsidian, |d| d.text_color(g.muted))
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .hover(|s| s.bg(g.hover))
                    .when(!ssh_view, |d| d.on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.new_tab(window, cx))))
                    .when(ssh_view, |d| {
                        d.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.toggle_island_picker(ev.position, cx);
                            }),
                        )
                    })
                    .child(new_tab),
            )
    }
}

impl Shell {
    fn toggle_island_picker(&mut self, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        self.island_picker = if self.island_picker.is_some() { None } else { Some(at) };
        cx.notify();
    }

    /// The saved profiles or SSH servers (with their groups, menus, drag and « + »), over the island:
    /// one clicked opens (or shows) it.
    pub(super) fn island_picker_layer(&self, window: &Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        self.island_picker?;
        let g = &cx.global::<crate::ui::Look>().glass.clone();
        // The SSH section's home keeps the island's tabs: the list opens over it too.
        if self.kind() == GroupKind::Databases || self.page.is_some_and(|p| p != super::Page::Servers) {
            return None;
        }
        let t = self.config.settings.language.strings();
        let kind = self.kind();
        let ssh = kind == GroupKind::Ssh;
        let accent = g.accent;
        let pill = |id: &'static str, label: String, primary: bool| {
            div()
                .id(id)
                .h(px(30.))
                .px(px(12.))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .whitespace_nowrap()
                .rounded_full()
                .cursor_pointer()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .when(primary, |d| d.bg(accent).text_color(g.on_accent).hover(|s| s.opacity(0.9)))
                .when(!primary, |d| d.bg(g.hover).text_color(g.text).hover(|s| s.bg(g.picked)))
                .child(label)
        };
        let header = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(4.))
            .pt(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_1().text_size(px(16.)).font_weight(FontWeight::BOLD).child(if ssh { t.island_open_ssh } else { t.island_open_profile }))
                    .child(small_button(g, "island-picker-close", "x").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.island_picker = None;
                        cx.notify();
                    }))),
            )
            .child(div().text_size(px(12.)).text_color(g.muted).child(if ssh { t.island_picker_hint_ssh } else { t.island_picker_hint_local }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .pt(px(2.))
                    .when(ssh, |d| {
                        d.child(pill("island-new-host", format!("+  {}", t.island_new_ssh), true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.island_picker = None;
                            this.island_action(PaneAction::NewHost, window, cx);
                        })))
                    })
                    // A menu: its arrow says so.
                    .child(pill("island-more", if ssh { t.island_more.to_owned() } else { format!("+  {}", t.new_group) }, false).when(ssh, |d| d.child(crate::ui::icons::icon("chevron-down", 11., g.muted))).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if ssh {
                                this.open_plus_menu(kind, ev.position, cx);
                            } else {
                                this.island_action(PaneAction::NewGroup(kind), window, cx);
                            }
                        }),
                    )),
            );
        // Beside the island, from near its top to the window's bottom (at most 640).
        let vh = f32::from(window.viewport_size().height);
        let top = 56.0_f32;
        let height = (vh - top - super::GAP).clamp(200.0, 640.0);
        let panel = glass_panel(g)
            .id("island-picker-panel")
            .occlude()
            .bg(with_alpha_hsla(g.panel, 0.97))
            .absolute()
            .left(px(super::GAP + self.island_w() + super::GAP))
            .top(px(top))
            .w(px(self.island_w() + 40.))
            .h(px(height))
            .p(px(10.))
            .rounded(px(18.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                // A menu or a dialog of the list itself keeps it open.
                if this.menu.is_none() {
                    this.island_picker = None;
                    cx.notify();
                }
            }))
            .child(header)
            .child(div().h(px(1.)).mx(px(4.)).bg(g.edge))
            .child(self.items(g, true, cx));
        Some(panel.into_any_element())
    }

    /// Over the tabs: their title and, with several terminals, closing them all.
    fn tabs_heading(&self, g: &Glass, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.config.settings.language.strings();
        let ssh = self.kind() == GroupKind::Ssh;
        // Every SSH session closes at once even when there is one (as egui's heading did).
        let several = self.tabs_of(ssh).len() > usize::from(!ssh);
        let title = if ssh { t.island_ssh_tabs } else { t.cat_local };
        div()
            .flex()
            .items_center()
            .pt(px(6.))
            .px(px(4.))
            .child(div().flex_1().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(g.muted).child(title.to_uppercase()))
            .child(
                small_button(g, "island-picker", "list")
                    .when(self.island_picker.is_some(), |d| d.bg(g.picked))
                    .tooltip(super::tree::tooltip(if ssh { t.island_open_ssh } else { t.island_open_profile }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.toggle_island_picker(ev.position, cx);
                        }),
                    ),
            )
            // Under SSH: some servers shared with a colleague (a file to send).
            .when(ssh, |d| {
                d.child(small_button(g, "island-share", "share").tooltip(super::tree::tooltip(t.share_title)).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_share(cx))))
            })
            // Under SSH: a new server (or group, or import); under Local: a new terminal.
            .child(
                small_button(g, "island-create", "plus")
                    .tooltip(super::tree::tooltip(if ssh { t.island_new_ssh } else { t.new_tab }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if ssh {
                                this.open_plus_menu(GroupKind::Ssh, ev.position, cx);
                            } else {
                                this.new_tab(window, cx);
                            }
                        }),
                    ),
            )
            .when(several, |d| d.child(small_button(g, "tabs-close-all", "x").on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.island_action(PaneAction::CloseAll(ssh), window, cx)))))
    }
}

pub(super) fn small_button(g: &Glass, id: &'static str, glyph: &'static str) -> gpui::Stateful<gpui::Div> {
    div().id(id).group(id).size(px(24.)).flex_none().rounded_full().flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(g.hover)).child(crate::ui::icons::icon(glyph, 14., g.muted).group_hover(id, |s| s.text_color(g.text)))
}

fn relative_h(f: f32) -> gpui::DefiniteLength {
    gpui::relative(f)
}
