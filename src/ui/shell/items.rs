//! What the island does to the profiles, SSH hosts and groups: a tab kept as a profile, a copy, a
//! deletion, a move into a group, the hosts imported; their menus and the list's "+" menu.

use gpui::{Context, Window};
use uuid::Uuid;

use super::Shell;
use super::island::Target;
use super::panebar::{Entry, Menu, PaneAction};
use crate::config::{self, GroupKind, Profile};
use crate::ssh::{self, SshHost};
use crate::ui::Shared;

impl Shell {
    /// Tab `index` kept as a new profile (it stays in sync with it).
    pub(super) fn save_as_profile(&mut self, index: usize, cx: &gpui::App) {
        let Some(tab) = self.tabs.get_mut(index) else { return };
        if tab.name.is_none() {
            tab.name = Some(tab.title(cx));
        }
        let id = Uuid::new_v4();
        tab.profile = Some(id);
        let state = tab.state(cx);
        self.config.profiles.push(Profile { id, tab: state, commands: Vec::new(), extra: Default::default() });
        self.config.normalize();
    }

    pub(super) fn delete_profile(&mut self, id: Uuid, cx: &mut gpui::App) {
        self.config.profiles.retain(|p| p.id != id);
        cx.global_mut::<Shared>().closed.retain(|c| c.profile != Some(id));
        for tab in self.tabs.iter_mut().filter(|t| t.profile == Some(id)) {
            tab.profile = None;
        }
    }

    pub(super) fn delete_host(&mut self, id: Uuid) {
        self.config.ssh.retain(|h| h.id != id);
        ssh::delete_password(id);
        // Open sessions keep running as plain tabs.
        for tab in self.tabs.iter_mut().filter(|t| t.ssh == Some(id)) {
            tab.ssh = None;
        }
    }

    /// "Name (copy)", or "Name (copy 2)"... the first one not taken.
    pub(super) fn copy_name(&self, name: &str, taken: impl Fn(&str) -> bool) -> String {
        let suffix = self.config.settings.language.strings().copy_suffix;
        (1..).map(|n| if n == 1 { format!("{name} ({suffix})") } else { format!("{name} ({suffix} {n})") }).find(|candidate| !taken(candidate)).expect("some name is free")
    }

    /// A profile is copied right after itself; a host opens in the editor as a new one (with the same
    /// saved password), to change its address or user before saving.
    fn duplicate_item(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let group = self.config.groups.iter().find(|g| g.items.contains(&id)).map(|g| g.id);
        if let Some(host) = self.config.ssh.iter().find(|h| h.id == id) {
            let mut copy = host.clone();
            copy.id = Uuid::new_v4();
            copy.imported = false;
            copy.name = self.copy_name(&host.name, |n| self.config.ssh.iter().any(|h| h.name == n));
            let password = host.uses_saved_password().then(|| ssh::load_password(id)).flatten();
            copy.password_saved = false;
            self.open_host_editor(copy, true, group, password, window, cx);
            return;
        }
        // An open profile tab has the latest layout: saved first.
        self.sync(cx);
        let t = self.config.settings.language.strings();
        let Some(profile) = self.config.profiles.iter().find(|p| p.id == id) else { return };
        let mut copy = profile.clone();
        copy.id = Uuid::new_v4();
        let name = profile.name(t.untitled).to_owned();
        copy.tab.name = Some(self.copy_name(&name, |n| self.config.profiles.iter().any(|p| p.tab.name.as_deref() == Some(n))));
        let new_id = copy.id;
        let index = self.config.profiles.iter().position(|p| p.id == id).map_or(self.config.profiles.len(), |i| i + 1);
        self.config.profiles.insert(index, copy);
        let list = match group.and_then(|g| self.config.groups.iter_mut().find(|x| x.id == g)) {
            Some(g) => &mut g.items,
            None => &mut self.config.ungrouped,
        };
        let at = list.iter().position(|i| *i == id).map_or(list.len(), |i| i + 1);
        list.insert(at, new_id);
    }

    /// The hosts of ~/.ssh/config (or of PuTTY) Ronnie doesn't have yet.
    fn new_hosts(&self, putty: bool) -> std::io::Result<Vec<SshHost>> {
        let hosts = if putty { ssh::import_putty_sessions()? } else { ssh::import_ssh_config()? };
        Ok(hosts.into_iter().filter(|host| !self.config.ssh.iter().any(|h| h.name == host.name && h.host == host.host)).collect())
    }

    fn import_ssh(&mut self, putty: bool) {
        match self.new_hosts(putty) {
            Ok(hosts) => {
                self.config.ssh.extend(hosts);
                self.config.normalize();
            }
            Err(e) => {
                let t = self.config.settings.language.strings();
                self.errors.push(format!("{} : {e}", t.ssh_import_failed));
            }
        }
    }

    /// A new group (inside `parent`), its name typed at once.
    fn new_group(&mut self, kind: GroupKind, parent: Option<Uuid>, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let mut group = config::Group::new(t.new_group_name, kind);
        group.parent = parent;
        if let Some(p) = parent.and_then(|p| self.config.groups.iter_mut().find(|g| g.id == p)) {
            p.collapsed = false;
        }
        let (id, name) = (group.id, group.name.clone());
        self.config.groups.push(group);
        self.start_island_rename(Target::Group(id), name, window, cx);
    }

    /// Its items and sub-groups stay, in the group it was in (or outside groups).
    fn delete_group(&mut self, id: Uuid) {
        let Some(index) = self.config.groups.iter().position(|g| g.id == id) else { return };
        let group = self.config.groups.remove(index);
        for g in self.config.groups.iter_mut().filter(|g| g.parent == Some(id)) {
            g.parent = group.parent;
        }
        match group.parent.and_then(|p| self.config.groups.iter_mut().find(|g| g.id == p)) {
            Some(parent) => parent.items.extend(group.items),
            None => self.config.ungrouped.extend(group.items),
        }
    }

    /// Item `id` moved to the end of a group (None: outside groups).
    fn move_item(&mut self, id: Uuid, group: Option<Uuid>) {
        self.config.unplace(id);
        match group.and_then(|g| self.config.groups.iter_mut().find(|x| x.id == g)) {
            Some(g) => g.items.push(id),
            None => self.config.ungrouped.push(id),
        }
    }

    /// What the island's management menus do; false: not one of theirs.
    pub(super) fn item_action(&mut self, action: &PaneAction, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match *action {
            PaneAction::EditItem(id) => {
                if self.config.ssh.iter().any(|h| h.id == id) {
                    self.edit_host(Some(id), window, cx);
                } else if self.config.databases.iter().any(|c| c.id == id) {
                    self.edit_db(Some(id), window, cx);
                } else {
                    self.edit_profile(id, window, cx);
                }
            }
            PaneAction::RenameItem(id) => {
                let t = self.config.settings.language.strings();
                if let Some(p) = self.config.profiles.iter().find(|p| p.id == id) {
                    let name = p.name(t.untitled).to_owned();
                    self.start_island_rename(Target::Item(id), name, window, cx);
                }
            }
            PaneAction::Duplicate(id) if self.config.databases.iter().any(|c| c.id == id) => self.duplicate_db(id, window, cx),
            PaneAction::Duplicate(id) => self.duplicate_item(id, window, cx),
            PaneAction::DeleteItem(id) => {
                if self.config.ssh.iter().any(|h| h.id == id) {
                    self.delete_host(id);
                } else if self.config.databases.iter().any(|c| c.id == id) {
                    self.delete_db(id, window, cx);
                } else {
                    self.delete_profile(id, cx);
                }
            }
            PaneAction::MoveItem(id, group) => {
                // Those picked with it go along.
                if self.selected_items.contains(&id) {
                    let ids = self.selected_items.clone();
                    self.move_items(ids, group);
                } else {
                    self.move_item(id, group);
                }
            }
            PaneAction::NewGroupWith(id) => {
                let Some(kind) = self.config.item_kind(id) else { return true };
                let t = self.config.settings.language.strings();
                let mut group = config::Group::new(t.new_group_name, kind);
                self.config.unplace(id);
                group.items.push(id);
                let (gid, name) = (group.id, group.name.clone());
                self.config.groups.push(group);
                self.start_island_rename(Target::Group(gid), name, window, cx);
            }
            PaneAction::NewHost => self.edit_host(None, window, cx),
            PaneAction::ImportShared => self.pick_share(window, cx),
            PaneAction::NewDb => self.edit_db(None, window, cx),
            PaneAction::AddLocalDb => self.add_local_db(window, cx),
            PaneAction::NewGroup(kind) => self.new_group(kind, None, window, cx),
            PaneAction::NewSubgroup(parent) => {
                let Some(kind) = self.config.groups.iter().find(|g| g.id == parent).map(|g| g.kind()) else { return true };
                self.new_group(kind, Some(parent), window, cx);
            }
            PaneAction::ImportSsh(putty) => self.import_ssh(putty),
            PaneAction::RenameGroup(id) => {
                if let Some(name) = self.config.groups.iter().find(|g| g.id == id).map(|g| g.name.clone()) {
                    self.start_island_rename(Target::Group(id), name, window, cx);
                }
            }
            PaneAction::DeleteGroup(id) => self.delete_group(id),
            PaneAction::ReconnectTab(i) => {
                if let Some(tab) = self.tabs.get(i) {
                    let panes = tab.layout.leaves();
                    self.reconnect(i, &panes, cx);
                    self.show(i, window, cx);
                }
            }
            PaneAction::CloseAll(ssh) => self.request_close(super::Closing::All(ssh), window, cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    /// "Move to": outside groups, or into another group of its kind (sub-groups under theirs), or a new one.
    fn move_to_entry(&self, id: Uuid, kind: GroupKind) -> Entry {
        let t = self.config.settings.language.strings();
        let current = self.config.groups.iter().find(|g| g.items.contains(&id)).map(|g| g.id);
        let mut entries = vec![Entry::Item { label: t.no_group.to_owned(), hint: String::new(), enabled: current.is_some(), action: PaneAction::MoveItem(id, None), checked: None, mono: false }];
        for g in self.groups_in_order(kind) {
            let depth = self.config.group_depth(g.id);
            let label = format!("{}{}", "   ".repeat(depth), g.name);
            entries.push(Entry::Item { label, hint: String::new(), enabled: current != Some(g.id), action: PaneAction::MoveItem(id, Some(g.id)), checked: None, mono: false });
        }
        entries.push(Entry::Separator);
        entries.push(Entry::item_owned(t.new_group.to_owned(), PaneAction::NewGroupWith(id)));
        let picked = self.selected_items.len();
        let label = if picked > 1 && self.selected_items.contains(&id) { t.move_n_to.replace("{n}", &picked.to_string()) } else { t.move_to.to_owned() };
        Entry::Sub { label, entries }
    }

    /// The groups of a kind, each followed by its sub-groups.
    fn groups_in_order(&self, kind: GroupKind) -> Vec<&config::Group> {
        fn push<'a>(config: &'a config::Config, kind: GroupKind, parent: Option<Uuid>, depth: usize, out: &mut Vec<&'a config::Group>) {
            if depth > config.groups.len() {
                return;
            }
            for g in config.groups.iter().filter(|g| g.kind() == kind && g.parent == parent) {
                out.push(g);
                push(config, kind, Some(g.id), depth + 1, out);
            }
        }
        let mut out = Vec::new();
        push(&self.config, kind, None, 0, &mut out);
        out
    }

    /// The right-click menu of a profile or an SSH host.
    pub(super) fn item_entries(&self, id: Uuid) -> Vec<Entry> {
        let t = self.config.settings.language.strings();
        let ssh = self.config.ssh.iter().any(|h| h.id == id);
        let open = self.tabs.iter().position(|tab| tab.profile == Some(id) || tab.ssh == Some(id) || tab.db == Some(id));
        let mut entries = vec![Entry::item_owned(if ssh { t.connect } else { t.open }.into(), PaneAction::OpenItem(id))];
        if self.config.databases.iter().any(|c| c.id == id) {
            entries.push(Entry::item_owned(t.edit.into(), PaneAction::EditItem(id)));
            entries.push(Entry::item_owned(t.duplicate.into(), PaneAction::Duplicate(id)));
            entries.push(self.move_to_entry(id, GroupKind::Databases));
            return entries;
        }
        entries.push(Entry::item_owned(t.edit.into(), PaneAction::EditItem(id)));
        if !ssh {
            entries.push(Entry::item_owned(t.rename.into(), PaneAction::RenameItem(id)));
        }
        entries.push(Entry::item_owned(t.duplicate.into(), PaneAction::Duplicate(id)));
        if let (Some(i), true) = (open, ssh) {
            entries.push(Entry::item_owned(t.reconnect.into(), PaneAction::ReconnectTab(i)));
        }
        entries.push(self.move_to_entry(id, if ssh { GroupKind::Ssh } else { GroupKind::Profiles }));
        entries
    }

    /// The end of an item's menu: delete.
    pub(super) fn item_entries_end(&self, id: Uuid) -> Vec<Entry> {
        let t = self.config.settings.language.strings();
        vec![Entry::item_owned(t.delete.into(), PaneAction::DeleteItem(id))]
    }

    /// The right-click menu of a group.
    pub(super) fn open_group_menu(&mut self, id: Uuid, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(kind) = self.config.groups.iter().find(|g| g.id == id).map(|g| g.kind()) else { return };
        let entries = vec![
            Entry::item_owned(t.rename.into(), PaneAction::RenameGroup(id)),
            Entry::item_owned(t.new_subgroup.into(), PaneAction::NewSubgroup(id)),
            Entry::item_owned(t.new_group.into(), PaneAction::NewGroup(kind)),
            Entry::Separator,
            Entry::item_owned(t.delete_group.into(), PaneAction::DeleteGroup(id)),
        ];
        self.menu = Some(Menu::new(at, entries));
        cx.notify();
    }

    /// The list's "+": a new host (SSH), a new group, the hosts to import.
    pub(super) fn open_plus_menu(&mut self, kind: GroupKind, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let mut entries = Vec::new();
        if kind == GroupKind::Ssh {
            entries.push(Entry::item_owned(t.new_host.into(), PaneAction::NewHost));
            entries.push(Entry::item_owned(t.db_new_connection.into(), PaneAction::NewDb));
        }
        if kind == GroupKind::Databases {
            entries.push(Entry::item_owned(t.db_new_connection.into(), PaneAction::NewDb));
        }
        entries.push(Entry::item_owned(t.new_group.into(), PaneAction::NewGroup(kind)));
        if kind == GroupKind::Ssh {
            let new_ssh = self.new_hosts(false).map_or(0, |h| h.len());
            let new_putty = self.new_hosts(true).map_or(0, |h| h.len());
            entries.push(Entry::Separator);
            entries.push(Entry::item_owned(t.share_import_menu.into(), PaneAction::ImportShared));
            if new_ssh > 0 {
                entries.push(Entry::item_owned(t.ssh_import_menu.replace("{n}", &new_ssh.to_string()), PaneAction::ImportSsh(false)));
            }
            if new_putty > 0 {
                entries.push(Entry::item_owned(t.ssh_import_putty_menu.replace("{n}", &new_putty.to_string()), PaneAction::ImportSsh(true)));
            }
        }
        self.menu = Some(Menu::new(at, entries));
        cx.notify();
    }
}
