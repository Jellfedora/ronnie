//! What is saved to disk: the config (settings and profiles, one JSON file the user can edit or export)
//! and the session (open and recently closed tabs, window), which is state rather than config.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use ecolor::Color32;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::i18n::Lang;
use crate::pane::Axis;

/// How many closed tabs are remembered.
pub const MAX_CLOSED: usize = 15;
/// Named panes closed, kept to be reopened.
pub const MAX_CLOSED_PANES: usize = 20;

/// A tab's split layout, with what each pane runs.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Layout {
    Pane {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
        /// Identifies the pane's command history file (see `shell`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        history: Option<Uuid>,
        /// Name given to the pane (shown in its strip).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Commands typed in the pane when it starts (one a line), and again when relaunched.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        startup: Option<String>,
        /// The Node.js version its shell uses ("v22.11.0", installed by Ronnie: see `crate::node`);
        /// none: the system's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<String>,
    },
    Split {
        axis: Axis,
        ratio: f32,
        a: Box<Layout>,
        b: Box<Layout>,
    },
}

impl Layout {
    /// Number of panes.
    pub fn panes(&self) -> usize {
        match self {
            Layout::Pane { .. } => 1,
            Layout::Split { a, b, .. } => a.panes() + b.panes(),
        }
    }

    /// Directories of its panes, in order.
    pub fn cwds(&self) -> Vec<Option<PathBuf>> {
        match self {
            Layout::Pane { cwd, .. } => vec![cwd.clone()],
            Layout::Split { a, b, .. } => {
                let mut all = a.cwds();
                all.extend(b.cwds());
                all
            }
        }
    }

    /// Sets the directories of its panes, in order (as returned by `cwds`).
    pub fn set_cwds(&mut self, cwds: &mut impl Iterator<Item = Option<PathBuf>>) {
        match self {
            Layout::Pane { cwd, .. } => {
                if let Some(new) = cwds.next() {
                    *cwd = new;
                }
            }
            Layout::Split { a, b, .. } => {
                a.set_cwds(cwds);
                b.set_cwds(cwds);
            }
        }
    }

    /// History ids of its panes.
    pub fn histories(&self, out: &mut Vec<Uuid>) {
        match self {
            Layout::Pane { history, .. } => out.extend(*history),
            Layout::Split { a, b, .. } => {
                a.histories(out);
                b.histories(out);
            }
        }
    }
}

impl Default for Layout {
    fn default() -> Self {
        Layout::Pane { cwd: None, history: None, name: None, startup: None, node: None }
    }
}

/// Everything needed to rebuild a tab.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct TabState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "hex_color")]
    pub color: Option<Color32>,
    #[serde(default)]
    pub layout: Layout,
    /// Index of the focused pane, in layout order.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub focused: usize,
    /// The folder its file tree starts from, in the VS Code layout (None: its first pane's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<PathBuf>,
}

fn is_zero(v: &usize) -> bool {
    *v == 0
}

/// A saved tab that can be opened again at any time.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Profile {
    pub id: Uuid,
    #[serde(flatten)]
    pub tab: TabState,
    /// Commands saved for this profile, written at the prompt on demand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
    /// Fields written by another version of Ronnie: kept as they are, so that running an older or newer
    /// version never erases them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Profile {
    pub fn name<'a>(&'a self, untitled: &'a str) -> &'a str {
        self.tab.name.as_deref().unwrap_or(untitled)
    }
}

/// Everything the user configures, stored in `config.json`.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Config {
    #[serde(flatten)]
    pub settings: Settings,
    /// Saved tabs: name, color, split layout and each pane's directory.
    #[serde(default)]
    pub profiles: Vec<Profile>,
    /// SSH connections. Passwords are in passwords.json, encrypted (see `ssh`).
    #[serde(default)]
    pub ssh: Vec<crate::ssh::SshHost>,
    /// Sidebar arrangement of profiles, SSH hosts and databases: first those outside any group, then the
    /// groups.
    #[serde(default)]
    pub ungrouped: Vec<Uuid>,
    #[serde(default)]
    pub groups: Vec<Group>,
    /// Commands saved for every terminal (the ⚡ menu), written at the prompt on demand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
    /// Names given to saved commands (of any list), shown instead of the command.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub command_names: std::collections::BTreeMap<String, String>,
    /// MariaDB / MySQL servers. Passwords are in passwords.json, encrypted, like the SSH ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub databases: Vec<DbConnection>,
    /// The user's projects ("My projects"), served locally: see `crate::projects`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<crate::projects::Project>,
    /// Fields written by another version of Ronnie: kept as they are, so that running an older or newer
    /// version never erases them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// What kind of server a database connection talks to.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    /// MariaDB or MySQL.
    #[default]
    Mysql,
    /// Microsoft SQL Server.
    Sqlserver,
}

impl Engine {
    pub fn is_mysql(&self) -> bool {
        *self == Engine::Mysql
    }

    pub fn default_port(self) -> u16 {
        match self {
            Engine::Mysql => 3306,
            Engine::Sqlserver => 1433,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Engine::Mysql => "MariaDB / MySQL",
            Engine::Sqlserver => "SQL Server",
        }
    }
}

/// A MariaDB / MySQL or SQL Server server to browse.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct DbConnection {
    pub id: Uuid,
    pub name: String,
    #[serde(default, skip_serializing_if = "Engine::is_mysql")]
    pub engine: Engine,
    /// Address or name; "localhost" goes through the local socket, as for the mysql client. SQL Server:
    /// `server\instance` for a named instance (found through the SQL Server Browser unless a port is given).
    pub host: String,
    #[serde(default = "default_db_port")]
    pub port: u16,
    pub user: String,
    /// Database opened first (none: the list of all).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "hex_color")]
    pub color: Option<ecolor::Color32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub password_saved: bool,
    /// Reached through this SSH host (a port forward): `host` and `port` are then as seen from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh: Option<Uuid>,
    /// SQL Server: accept the server's certificate without checking it (often self-signed).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trust_cert: bool,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn default_db_port() -> u16 {
    3306
}

impl DbConnection {
    pub fn new() -> Self {
        Self { id: Uuid::new_v4(), name: String::new(), engine: Engine::Mysql, host: "localhost".into(), port: 3306, user: String::new(), database: None, color: None, password_saved: false, ssh: None, trust_cert: false, extra: Default::default() }
    }

    /// `user@host:port`, for display.
    pub fn address(&self) -> String {
        if self.port == self.engine.default_port() { format!("{}@{}", self.user, self.host) } else { format!("{}@{}:{}", self.user, self.host, self.port) }
    }
}

/// What a sidebar group holds (each kind is listed in its own section).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GroupKind {
    Profiles,
    Ssh,
    Databases,
}

/// A named, collapsible set of profiles, SSH hosts or databases in the sidebar.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Group {
    pub id: Uuid,
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapsed: bool,
    /// Profile, SSH host or database ids, in display order.
    #[serde(default)]
    pub items: Vec<Uuid>,
    /// A group of local profiles (in the LOCAL section) rather than of SSH hosts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local: bool,
    /// A group of database connections (in the Databases section).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub db: bool,
    /// The group it is a sub-group of (None: at the top of its section).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Uuid>,
    /// Fields written by another version of Ronnie: kept as they are, so that running an older or newer
    /// version never erases them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Group {
    pub fn new(name: &str, kind: GroupKind) -> Self {
        let (local, db) = (kind == GroupKind::Profiles, kind == GroupKind::Databases);
        Self { id: Uuid::new_v4(), name: name.to_owned(), collapsed: false, items: Vec::new(), local, db, parent: None, extra: Default::default() }
    }

    pub fn kind(&self) -> GroupKind {
        match (self.db, self.local) {
            (true, _) => GroupKind::Databases,
            (false, true) => GroupKind::Profiles,
            (false, false) => GroupKind::Ssh,
        }
    }
}

impl Config {
    /// What kind of sidebar item `id` is (None: none that exists).
    pub fn item_kind(&self, id: Uuid) -> Option<GroupKind> {
        if self.profiles.iter().any(|p| p.id == id) {
            Some(GroupKind::Profiles)
        } else if self.ssh.iter().any(|h| h.id == id) {
            Some(GroupKind::Ssh)
        } else if self.databases.iter().any(|c| c.id == id) {
            Some(GroupKind::Databases)
        } else {
            None
        }
    }

    /// Keeps the sidebar arrangement consistent with the existing profiles, hosts and databases: unknown
    /// or duplicate ids are dropped, new items are placed (in the group named by an imported host, if any).
    pub fn normalize(&mut self) {
        let known: Vec<Uuid> = self.profiles.iter().map(|p| p.id).chain(self.ssh.iter().map(|h| h.id)).chain(self.databases.iter().map(|c| c.id)).collect();
        let mut seen = std::collections::HashSet::new();
        let mut keep = |id: &Uuid| known.contains(id) && seen.insert(*id);
        self.ungrouped.retain(&mut keep);
        for group in &mut self.groups {
            group.items.retain(&mut keep);
        }
        for host in &mut self.ssh {
            let Some(name) = host.group.take() else {
                continue;
            };
            if seen.contains(&host.id) {
                continue;
            }
            let index = match self.groups.iter().position(|g| g.name == name) {
                Some(i) => i,
                None => {
                    self.groups.push(Group::new(&name, GroupKind::Ssh));
                    self.groups.len() - 1
                }
            };
            self.groups[index].items.push(host.id);
            seen.insert(host.id);
        }
        // Profiles live in local groups, hosts in SSH groups and databases in database groups (groups
        // made before the LOCAL / SSH split may mix profiles and hosts): a group of profiles only becomes
        // local, misplaced items leave their group.
        let is_profile = |id: &Uuid| self.profiles.iter().any(|p| p.id == *id);
        let kinds: std::collections::HashMap<Uuid, GroupKind> = known.iter().filter_map(|id| Some((*id, self.item_kind(*id)?))).collect();
        for group in &mut self.groups {
            if group.kind() == GroupKind::Ssh && !group.items.is_empty() && group.items.iter().all(is_profile) {
                group.local = true;
            }
            let kind = group.kind();
            let (keep, misplaced): (Vec<Uuid>, Vec<Uuid>) = group.items.iter().partition(|id| kinds.get(id) == Some(&kind));
            group.items = keep;
            self.ungrouped.extend(misplaced);
        }
        for id in known {
            if seen.insert(id) {
                self.ungrouped.push(id);
            }
        }
        // A sub-group's parent exists, is of its kind and isn't nested in it (else it goes to the top).
        for i in 0..self.groups.len() {
            let Some(parent) = self.groups[i].parent else { continue };
            let kind = self.groups[i].kind();
            let fits = self.groups.iter().any(|g| g.id == parent && g.kind() == kind) && !self.group_and_subgroups(self.groups[i].id).contains(&parent);
            if !fits {
                self.groups[i].parent = None;
            }
        }
    }

    /// The group `id` and every group nested in it, at any depth.
    pub fn group_and_subgroups(&self, id: Uuid) -> Vec<Uuid> {
        let mut found = vec![id];
        let mut i = 0;
        while i < found.len() {
            let parent = found[i];
            found.extend(self.groups.iter().filter(|g| g.parent == Some(parent) && !found.contains(&g.id)).map(|g| g.id).collect::<Vec<_>>());
            i += 1;
        }
        found
    }

    /// How many groups `id` is nested in.
    pub fn group_depth(&self, id: Uuid) -> usize {
        let mut depth = 0;
        let mut parent = self.groups.iter().find(|g| g.id == id).and_then(|g| g.parent);
        while let Some(p) = parent.filter(|_| depth < self.groups.len()) {
            depth += 1;
            parent = self.groups.iter().find(|g| g.id == p).and_then(|g| g.parent);
        }
        depth
    }

    /// Removes an item from wherever it is in the sidebar.
    pub fn unplace(&mut self, id: Uuid) {
        self.ungrouped.retain(|i| *i != id);
        for group in &mut self.groups {
            group.items.retain(|i| *i != id);
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("config serializes")
    }

    /// Parses the config; the error names the line and column of the mistake. Entries this version
    /// can't read (a profile, host or group written by a newer version, say) don't make the whole file
    /// fail: they are kept aside under "unreadable_<list>" and written back as they were. An unknown
    /// language falls back to the default one.
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        let mut value: serde_json::Value = serde_json::from_str(text)?;
        if let Some(map) = value.as_object_mut() {
            forget_games(map);
            if map.get("language").is_some_and(|l| serde_json::from_value::<Lang>(l.clone()).is_err()) {
                map.remove("language");
            }
            set_aside::<Profile>(map, "profiles");
            set_aside::<crate::ssh::SshHost>(map, "ssh");
            set_aside::<Group>(map, "groups");
            take_up_looks(map);
        }
        serde_json::from_value(value)
    }
}

/// What the games and the chat kept in the config, before they went: dropped when it is read.
const GONE: [&str; 51] = [
    "typing_scores", "blob_best", "mines_best", "runner_best", "riff_bests", "backstage_best", "bughunt_best", "bughunt_best_wave", "fish_cards", "fish_baits", "fish_dry",
    "jurassic_unlocked", "hyperspace_unlocked", "four_online_played", "wizard_unlocked", "open_streak", "open_last", "coffee_bests", "fish_budget", "fish_rod", "fish_bait",
    "progress_bases", "monday_best", "monday_seen", "monday_revives", "monday_escorts", "monday_letters", "monday_horde", "monday_agnes_card", "monday_gerard", "monday_wins",
    "monday_dailies", "riff_games", "tycoon", "christmas_unlocked", "openspace", "rewards_seal", "blob_skin", "game_sound", "player_name", "talk_read", "talk_last",
    "talk_nicknames", "talk_nicknames_synced", "talk_pseudo_asked", "emoji_recent", "emoji_skin", "game_usage", "telemetry", "notes_sync", "floor",
];

fn forget_games(map: &mut serde_json::Map<String, serde_json::Value>) {
    for key in GONE {
        map.remove(key);
    }
}

/// Moves the entries of the array `key` that don't parse as `T` to "unreadable_<key>".
fn set_aside<T: for<'de> Deserialize<'de>>(map: &mut serde_json::Map<String, serde_json::Value>, key: &str) {
    let Some(serde_json::Value::Array(items)) = map.get_mut(key) else { return };
    let (good, bad): (Vec<_>, Vec<_>) = std::mem::take(items).into_iter().partition(|v| serde_json::from_value::<T>(v.clone()).is_ok());
    *items = good;
    if !bad.is_empty() {
        let aside = map.entry(format!("unreadable_{key}")).or_insert_with(|| serde_json::Value::Array(Vec::new()));
        if let serde_json::Value::Array(list) = aside {
            list.extend(bad);
        }
    }
}

pub fn config_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("config.json"))
}

/// Loads `config.json`, or builds it from the files used by earlier versions.
pub fn load_config() -> Result<Config> {
    let path = config_path();
    if let Some(path) = path.as_ref().filter(|p| p.exists()) {
        let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut config = Config::from_json(&text).with_context(|| format!("reading {}", path.display()))?;
        config.normalize();
        return Ok(config);
    }
    #[derive(Deserialize, Default)]
    struct LegacyProfiles {
        #[serde(default)]
        profiles: Vec<Profile>,
    }
    let dir = config_dir();
    let profiles = load::<LegacyProfiles>(dir.as_ref().map(|d| d.join("profiles.json")))?.profiles;
    let settings = load::<Settings>(dir.as_ref().map(|d| d.join("settings.json")))?;
    let mut config = Config { settings, profiles, ..Default::default() };
    config.normalize();
    Ok(config)
}

/// Last modification time, to notice edits made in another editor.
pub fn modified(path: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Opens a folder in the system file manager.
pub fn open_folder(path: &Path) {
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(windows)]
    let program = "explorer";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";
    let _ = std::process::Command::new(program).arg(path).spawn();
}

/// Shows the file in the system file manager.
pub fn reveal(path: &Path) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn();
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct SessionTab {
    /// Profile this tab stays in sync with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<Uuid>,
    /// SSH host this tab is connected to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh: Option<Uuid>,
    /// Database server this tab browses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub db: Option<Uuid>,
    #[serde(flatten)]
    pub tab: TabState,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Session {
    #[serde(default)]
    pub tabs: Vec<SessionTab>,
    #[serde(default)]
    pub active: usize,
    /// Most recently closed last.
    #[serde(default)]
    pub closed: Vec<SessionTab>,
    /// Named panes closed (or with startup commands), most recent last: each a `Layout::Pane`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closed_panes: Vec<Layout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowState>,
    /// The other windows, with their own tabs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<SessionWindow>,
}

/// A window besides the main one.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct SessionWindow {
    #[serde(default)]
    pub tabs: Vec<SessionTab>,
    #[serde(default)]
    pub active: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowState>,
}

/// Window geometry in points. Position and size are those of the normal (not maximized) window.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct WindowState {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub fullscreen: bool,
}

/// User preferences.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Settings {
    #[serde(default)]
    pub language: Lang,
    /// Id of a built-in theme (see `theme::PRESETS`).
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Show each local pane's working directory in a strip above it.
    #[serde(default = "default_true")]
    pub show_cwd: bool,
    /// Look for a new release (on floor) at startup and every 10 minutes.
    #[serde(default = "default_true")]
    pub auto_update: bool,
    #[serde(default)]
    pub shortcuts: Shortcuts,
    /// Programs may write to the clipboard (OSC 52: vim, tmux, remote hosts...).
    #[serde(default = "default_true")]
    pub clipboard_from_programs: bool,
    /// Terminal text size, in points (Cmd +/- changes it).
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    /// Lines kept above the screen in each terminal.
    #[serde(default = "default_scrollback")]
    pub scrollback: usize,
    /// Size of the whole interface, terminal included (Cmd +/- changes it): 1.0 is 100 %.
    #[serde(default = "default_zoom")]
    pub ui_zoom: f32,
    /// Tell when a command that ran at least `notify_after` seconds ends out of sight.
    #[serde(default = "default_true")]
    pub notify_commands: bool,
    #[serde(default = "default_notify_after")]
    pub notify_after: u64,
    /// Where the notices of the window show (a long command ended in another tab).
    #[serde(default)]
    pub toast_position: ToastPosition,
    /// How to tell, Ronnie being in front (in the background, it is always the system's).
    #[serde(default)]
    pub notify_style: NotifyStyle,
    /// The sidebar folded into a narrow rail of badges.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sidebar_folded: bool,
    /// Sections of the sidebar folded to their title: local terminals, SSH hosts, databases.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_collapsed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ssh_collapsed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub db_collapsed: bool,
    /// Suggest files and folders for the path being typed in local terminals.
    #[serde(default = "default_true")]
    pub path_suggestions: bool,
    /// Show again, when Ronnie reopens, what each terminal showed.
    #[serde(default = "default_true")]
    pub restore_scrollback: bool,
    /// Ask before running a well-known destructive command (see `app::guard`).
    #[serde(default = "default_true")]
    pub metal_guard: bool,
    /// Show the SQL of a change made through the database view (a cell, a row, a column...) before it runs.
    #[serde(default = "default_true")]
    pub db_confirm_changes: bool,
    /// Ask before closing a tab or a pane whose programs are still running.
    #[serde(default = "default_true")]
    pub confirm_close_busy: bool,
    /// Show the animated "Ronnie" logo when the app starts.
    #[serde(default = "default_true")]
    pub splash: bool,
    /// The pointer's trail, one at a time (None: never chosen, none).
    #[serde(default)]
    pub trail: Option<Trail>,
    /// The pointer, one at a time (None: never chosen, the worn theme's own).
    #[serde(default)]
    pub pointer: Option<Pointer>,
    /// The companions, and whether the trail, the pointer and they go outside Ronnie (`app::desktop`).
    #[serde(default)]
    pub desktop_fx: DesktopFx,
    /// The five-legged sheep grazing at the foot of the terminals.
    #[serde(default = "default_true")]
    pub sheep: bool,
    /// Tips about Ronnie scrolling by at the bottom of the home page.
    #[serde(default = "default_true")]
    pub home_tips: bool,
    /// The machine's resources (CPU, GPU, memory, disks) at the bottom of the strip of categories.
    #[serde(default = "default_true")]
    pub resources_panel: bool,
    /// How the Obsidienne theme shows a tab's panes (see ui/shell/pile.rs).
    #[serde(default)]
    pub stage: Stage,
    /// The version of the tour of the features last shown (or skipped): a newer one is shown at launch.
    #[serde(default)]
    pub tour_version: u32,
    /// The home page's cards of SSH hosts and of database connections.
    #[serde(default = "default_true")]
    pub home_hosts: bool,
    #[serde(default = "default_true")]
    pub home_databases: bool,
    /// Claude's plan usage in the strip of the panes where Claude Code runs.
    #[serde(default = "default_true")]
    pub claude_usage: bool,
    /// The health of SSH servers (processor, memory, disk) in their panes' strip.
    #[serde(default = "default_true")]
    pub server_health: bool,
    /// Ronnie sets itself as Claude Code's status line command at launch (to get the usage); off once
    /// the user removed it.
    #[serde(default = "default_true")]
    pub claude_statusline: bool,
    /// Tell when Claude is done or waits for the user in a pane not on screen (through Claude Code's
    /// hooks, set by Ronnie).
    #[serde(default = "default_true")]
    pub claude_notify: bool,
    /// Tell Claude what Ronnie offers when its session starts in a pane (a hook of Claude Code's, set by
    /// Ronnie).
    #[serde(default = "default_true")]
    pub claude_context: bool,
    /// Note the projects worked on with Claude in the panes, and tell each session of the others (see
    /// `crate::worklog`). Off until the user says yes (asked once at launch, after the tour).
    #[serde(default)]
    pub claude_worklog: bool,
    /// The Claude button over Microsoft Teams's message box (macOS, `app::assist`). Off until the user
    /// turns it on.
    #[serde(default)]
    pub teams_claude: bool,
    /// The Claude button in Outlook's mail editor, in the browser (`crate::outlook`: the extension and
    /// its host declared). Off until the user turns it on.
    #[serde(default)]
    pub outlook_claude: bool,
    /// The account Claude's own answers are asked with (Outlook, Teams, the recap, the notes' clean-up:
    /// `recap::ask_claude`): its name, "claude-pro"; empty: the one Ronnie runs with.
    #[serde(default)]
    pub claude_account: String,
    /// The account the dock's Claude was asked with last (its name, "claude-pro"; empty: the one Ronnie
    /// runs with).
    #[serde(default)]
    pub assistant_account: String,
    /// The user answered whether to turn `claude_worklog` on (or set it in the settings).
    #[serde(default)]
    pub claude_worklog_asked: bool,
    /// The last Christmas season the theme was put on by itself (the year of its December; 0: never).
    #[serde(default)]
    pub christmas_worn: i32,
    /// The theme worn when the Christmas theme was put on by itself: given back once the season is over.
    #[serde(default)]
    pub theme_before_christmas: Option<String>,
    /// The Christmas theme's snow, fairy lights and sleigh (off: its colors and its winter night only).
    #[serde(default = "default_true")]
    pub christmas_motion: bool,
    /// The special themes' music (Gryffindor's opening tune).
    #[serde(default = "default_true")]
    pub theme_music: bool,
    /// The activity simulator (see awake.rs).
    #[serde(default)]
    pub keep_active: KeepActive,
    /// The music server.
    #[serde(default)]
    pub subsonic: Subsonic,
    /// The sidebar's notes section folded.
    #[serde(default)]
    pub notes_collapsed: bool,
    /// The category the sidebar shows, picked in its strip of icons.
    #[serde(default)]
    pub sidebar_category: Category,
    /// Categories left out of the sidebar.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_categories: Vec<Category>,
    /// The shortcuts left out of the panes' strip (see `app::BAR_ITEMS`; Claude's usage and the
    /// servers' health have their own settings).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pane_bar_hidden: Vec<String>,
    /// The order of the categories, as dragged in the strip (empty: the usual one).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub category_order: Vec<Category>,
    /// The order of the header's blocks, as dragged there (empty: the usual one).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub header_order: Vec<HeaderPart>,
    /// The folder the sidebar's file tree starts from (None: the home folder).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_root: Option<String>,
    /// The width of the file tree's panel, as dragged.
    #[serde(default = "default_files_width")]
    pub files_width: f32,
    /// The width of the island (the left column), as dragged by its right edge.
    #[serde(default = "default_island_width")]
    pub island_width: f32,
    /// Arrows on the cut edges of the profiles' bar, to scroll it with a click.
    #[serde(default = "default_true")]
    pub bar_arrows: bool,
    /// The Node.js version new terminals use (see `crate::node`); none: the system's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_default: Option<String>,
    /// The port the mail catcher listens on (see `crate::mailbox`).
    #[serde(default = "default_mail_port")]
    pub mail_port: u16,
    /// The mail catcher was running when Ronnie closed: it starts with it.
    #[serde(default)]
    pub mail_running: bool,
    /// The port the projects are served on (`http://<name>.localhost:<port>`).
    #[serde(default = "default_projects_port")]
    pub projects_port: u16,
    /// The folder of the projects: each folder in it is one, in "My projects".
    #[serde(default)]
    pub projects_dir: Option<PathBuf>,
    /// How the projects are sorted and grouped on their page and in the sidebar.
    #[serde(default)]
    pub projects_sort: crate::projects::Sort,
    #[serde(default)]
    pub projects_grouping: crate::projects::Grouping,
    /// The titles of the projects folded (their projects hidden), on their page and in the
    /// sidebar: "<grouping>:<title in lowercase>" (see `projpage::fold_key`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub projects_folded: std::collections::BTreeSet<String>,
    /// Project tracking: the profile each project is tied to on this machine (project id → profile),
    /// to open its tab from the project.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub track_profiles: std::collections::BTreeMap<String, Uuid>,
    /// Project tracking: the project last shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_selected: Option<String>,
    /// The wallpaper behind the glass: "aurore", "braise" or "ocean".
    #[serde(default = "default_wallpaper")]
    pub wallpaper: String,
    /// The interface's font, by family (empty: the system's; see `ui::UI_FONTS`).
    #[serde(default)]
    pub ui_font: String,
    /// The terminals' and the code's font, by family (see `ui::MONO_FONTS`).
    #[serde(default = "default_mono_font")]
    pub mono_font: String,
    /// The automatic backup (see app/backup.rs).
    #[serde(default)]
    pub auto_backup: AutoBackup,
    /// The week's recap in the notes (see recap.rs).
    #[serde(default)]
    pub recap: Recap,
    #[serde(default)]
    pub knock: Knock,
}

fn default_mail_port() -> u16 {
    crate::mailbox::DEFAULT_PORT
}

fn default_projects_port() -> u16 {
    crate::projects::DEFAULT_PORT
}

/// The companions (each its own choice), and whether they, the trail and the pointer go over every
/// screen, outside Ronnie too (`on`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct DesktopFx {
    /// The trail, the pointer and the companions over every screen, outside Ronnie too.
    pub on: bool,
    /// The droid rolling along the foot of the screen (Star Wars).
    pub droid: bool,
    /// The house-elf walking along the foot of the screen, waving his sock (Gryffindor).
    pub elf: bool,
    /// The unicorn galloping along the foot of the screen, a rainbow behind it (Wall Street).
    pub unicorn: bool,
    /// The zombies running across the screen at 10, shouting for the break (Lundi matin).
    pub horde: bool,
    /// Gérard, the kind zombie, strolling along the foot of the screen (Lundi matin).
    pub gerard: bool,
    /// The white direwolf cub trotting along the foot of the screen, sitting down to howl (Game of Thrones).
    pub wolf: bool,
    /// Santa's sleigh flying along the foot of the screen (Christmas).
    pub sleigh: bool,
    /// A snow shower over the screen now and then (Christmas).
    pub snow: bool,
    /// The delivery drone flying along the foot of the screen, dropping a parcel.
    pub drone: bool,
}

impl Default for DesktopFx {
    fn default() -> Self {
        Self { on: true, droid: true, elf: true, unicorn: true, horde: true, gerard: true, wolf: true, sleigh: true, snow: true, drone: true }
    }
}

/// The pointer's trail.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Trail {
    Off,
    /// Sparks.
    Sparks,
    /// Bank notes (Wall Street).
    Bills,
}

/// The pointer, drawn in place of the system's plain arrow (each a theme's).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Pointer {
    /// The system's own.
    System,
    /// Ronnie Métal's red and gold arrow.
    Metal,
    /// Star Wars' lightsaber.
    Saber,
    /// Gryffindor's wand.
    Wand,
    /// Game of Thrones' sword.
    Sword,
    /// Lundi matin's stapler.
    Stapler,
    /// Christmas' candy cane.
    Cane,
}

impl Pointer {
    pub const ALL: [Pointer; 7] = [Pointer::System, Pointer::Metal, Pointer::Saber, Pointer::Wand, Pointer::Sword, Pointer::Stapler, Pointer::Cane];

    /// The theme it comes with.
    pub fn theme(self) -> Option<&'static str> {
        match self {
            Pointer::System => None,
            Pointer::Metal => Some(crate::theme::METAL_THEME),
            Pointer::Saber => Some(crate::theme::HYPERSPACE_THEME),
            Pointer::Wand => Some(crate::theme::WIZARD_THEME),
            Pointer::Sword => Some(crate::theme::THRONES_THEME),
            Pointer::Stapler => Some(crate::theme::MONDAY_THEME),
            Pointer::Cane => Some(crate::theme::CHRISTMAS_THEME),
        }
    }
}

/// Settings written before the trail and the pointer were one choice each, and the companions shown
/// outside Ronnie by one switch: taken up as they were.
fn take_up_looks(map: &mut serde_json::Map<String, serde_json::Value>) {
    use serde_json::Value;
    let flag = |v: Option<&Value>, key: &str, default: bool| v.and_then(|v| v.get(key)).and_then(Value::as_bool).unwrap_or(default);
    if !map.contains_key("trail") && (map.contains_key("cursor_trail") || map.contains_key("money_trail")) {
        let old = |key: &str| map.get(key).and_then(Value::as_bool).unwrap_or(true);
        let (sparks, bills) = (old("cursor_trail"), old("money_trail"));
        let trail = match (sparks, bills) {
            (true, true) => None,
            (_, true) => Some("bills"),
            (true, false) => Some("sparks"),
            (false, false) => Some("off"),
        };
        if let Some(trail) = trail {
            map.insert("trail".into(), Value::from(trail));
        }
    }
    let fx = map.get("desktop_fx").cloned();
    if !map.contains_key("pointer") && (fx.is_some() || map.contains_key("theme_pointers")) {
        // The pointer over the screen first (it was over Ronnie too), else the worn theme's, unless off.
        let screen = ["wand", "saber", "sword"].into_iter().find(|k| flag(fx.as_ref(), k, false));
        let theme = map.get("theme").and_then(Value::as_str).unwrap_or_default().to_owned();
        let own = Pointer::ALL.into_iter().find(|p| p.theme() == Some(theme.as_str()));
        let pointer = match (screen, own) {
            (Some(p), _) => Some(p.to_owned()),
            (None, Some(p)) => {
                let key = match p {
                    Pointer::Metal => "metal",
                    Pointer::Saber => "saber",
                    Pointer::Wand => "wand",
                    Pointer::Sword => "sword",
                    _ => "stapler",
                };
                (!flag(map.get("theme_pointers"), key, true)).then(|| "system".to_owned())
            }
            (None, None) => None,
        };
        if let Some(pointer) = pointer {
            map.insert("pointer".into(), Value::from(pointer));
        }
    }
    if let Some(Value::Object(fx)) = map.get_mut("desktop_fx")
        && !fx.contains_key("on")
    {
        // Shown outside Ronnie if anything was; the companions only there were each switched apart.
        let was = |k: &str, default: bool| fx.get(k).and_then(Value::as_bool).unwrap_or(default);
        let on = ["trail", "sheep", "saber", "wand", "sword", "droid", "elf", "unicorn"].iter().any(|k| was(k, false)) || ["horde", "gerard"].iter().any(|k| was(k, true));
        fx.insert("on".into(), Value::from(on));
    }
    for key in ["cursor_trail", "money_trail", "theme_pointers"] {
        map.remove(key);
    }
}

/// A category of the sidebar: an icon in its strip, and what the panel next to it lists.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    #[default]
    Local,
    /// Retired (the file tree shows in the terminals' panel): still read from older configs, never shown.
    Files,
    Ssh,
    Db,
    Music,
    Notes,
    /// Retired (the games went): still read from older configs, never shown.
    Games,
    /// Development tools: the Node.js versions.
    Dev,
    /// Retired (the downloads went): still read from older configs, never shown.
    Modules,
    /// Retired (the chat went): still read from older configs, never shown.
    Talk,
    /// The user's sites, served locally with nginx and PHP: see `crate::projects`.
    Projects,
    /// Project tracking: tasks done, hour counters, quotes, kept on this computer (see `crate::track`).
    Track,
}

impl Category {
    pub const ALL: [Category; 7] = [Category::Local, Category::Projects, Category::Ssh, Category::Dev, Category::Music, Category::Notes, Category::Track];

    /// Retired: read from older configs, never shown (the databases are now with their servers, or in
    /// Local for this computer's).
    pub fn retired(self) -> bool {
        matches!(self, Category::Files | Category::Games | Category::Talk | Category::Modules | Category::Db)
    }

    /// Every category in the order `order` gives (dragged in the strip), those it leaves out after in
    /// their usual place.
    pub fn ordered(order: &[Category]) -> Vec<Category> {
        let mut all: Vec<Category> = Vec::with_capacity(Self::ALL.len());
        for c in order.iter().chain(Self::ALL.iter()) {
            if !all.contains(c) && !c.retired() {
                all.push(*c);
            }
        }
        all
    }
}

/// A block of the header, at the top right of the window: moved by dragging it.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum HeaderPart {
    /// The dock's Claude.
    Claude,
    Dock,
    Search,
    /// The machine's load, the notifications and the settings.
    Status,
}

impl HeaderPart {
    pub const ALL: [HeaderPart; 4] = [HeaderPart::Claude, HeaderPart::Dock, HeaderPart::Search, HeaderPart::Status];

    /// The blocks in this order, those missing from it at their usual place's end.
    pub fn ordered(order: &[HeaderPart]) -> Vec<HeaderPart> {
        let mut all: Vec<HeaderPart> = Vec::with_capacity(Self::ALL.len());
        for p in order.iter().chain(Self::ALL.iter()) {
            if !all.contains(p) {
                all.push(*p);
            }
        }
        all
    }

    /// `part` moved to where `target` is (after it when coming from its left, else before it).
    pub fn moved(order: &[HeaderPart], part: HeaderPart, target: HeaderPart) -> Vec<HeaderPart> {
        let mut all = Self::ordered(order);
        let (Some(from), Some(to)) = (all.iter().position(|p| *p == part), all.iter().position(|p| *p == target)) else { return all };
        if from != to {
            let p = all.remove(from);
            all.insert(to, p);
        }
        all
    }
}

/// Knocks on the MacBook bring Ronnie forward (see knock.rs): the user's sequence, the gaps between its
/// taps in milliseconds (empty: none recorded), how near it must be played, how light a tap may be.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Knock {
    pub on: bool,
    pub pattern: Vec<u32>,
    /// 0 strict, 1 normal, 2 loose.
    pub tolerance: u8,
    /// 1 (strong taps only) to 5 (light ones).
    pub sensitivity: u8,
}

impl Default for Knock {
    fn default() -> Self {
        Self { on: false, pattern: Vec::new(), tolerance: 1, sensitivity: 3 }
    }
}

/// The week's recap: each evening at `hour` o'clock the day goes into the week's note (Tuesday to
/// Tuesday). Off unless asked: the time spent is counted.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Recap {
    #[serde(default)]
    pub on: bool,
    #[serde(default = "default_recap_hour")]
    pub hour: u32,
    /// The user's instructions to Claude for the recap (the projects to leave out, their names).
    #[serde(default)]
    pub rules: String,
}

fn default_recap_hour() -> u32 {
    18
}

impl Default for Recap {
    fn default() -> Self {
        Self { on: false, hour: default_recap_hour(), rules: String::new() }
    }
}

/// The automatic backup: an export a day, and one when Ronnie closes, in a folder of the user's
/// choosing (a synced one: Nextcloud, Dropbox...).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct AutoBackup {
    /// None: off.
    pub folder: Option<PathBuf>,
    /// How often one is written.
    pub every: BackupEvery,
    /// One also written when Ronnie closes.
    pub on_close: bool,
    /// How many are kept (one a day at most): past that, the oldest are deleted.
    pub keep: u32,
    /// The backup password is saved (apart, as the other passwords): the passwords and SSH keys go in,
    /// sealed with it.
    pub password_saved: bool,
    /// The user answered whether to turn it on, asked once at launch (or set it in the settings).
    pub asked: bool,
}

impl Default for AutoBackup {
    fn default() -> Self {
        Self { folder: None, every: BackupEvery::Day, on_close: true, keep: 7, password_saved: false, asked: false }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum BackupEvery {
    #[default]
    Day,
    Week,
}

impl BackupEvery {
    pub const ALL: [BackupEvery; 2] = [BackupEvery::Day, BackupEvery::Week];

    pub fn days(self) -> i64 {
        match self {
            BackupEvery::Day => 1,
            BackupEvery::Week => 7,
        }
    }
}

/// The music server (Navidrome, Gonic, Airsonic… any that speaks the Subsonic API); its password is
/// saved apart (see subsonic.rs).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Subsonic {
    pub url: String,
    pub user: String,
    pub password_saved: bool,
    /// The radio's volume, 0 to 1.
    pub volume: f32,
}

impl Default for Subsonic {
    fn default() -> Self {
        Self { url: String::new(), user: String::new(), password_saved: false, volume: 0.7 }
    }
}

/// The activity simulator: on or off, the days and the hours it acts.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct KeepActive {
    pub enabled: bool,
    /// Monday first.
    pub days: [bool; 7],
    /// From, to (excluded): minutes since midnight.
    pub ranges: Vec<(u16, u16)>,
}

impl Default for KeepActive {
    /// Off; office hours when on: 8:30 to 12:00 and 14:00 to 18:00, Monday to Friday.
    fn default() -> Self {
        Self { enabled: false, days: [true, true, true, true, true, false, false], ranges: vec![(8 * 60 + 30, 12 * 60), (14 * 60, 18 * 60)] }
    }
}

pub const NOTIFY_AFTER_SECS: std::ops::RangeInclusive<u64> = 3..=600;

fn default_notify_after() -> u64 {
    10
}

fn default_files_width() -> f32 {
    216.0
}

pub fn default_island_width() -> f32 {
    280.0
}

fn default_zoom() -> f32 {
    1.0
}

pub const FONT_SIZES: std::ops::RangeInclusive<f32> = 9.0..=32.0;
pub const SCROLLBACK_LINES: std::ops::RangeInclusive<usize> = 1_000..=100_000;

pub fn default_font_size() -> f32 {
    14.0
}

fn default_scrollback() -> usize {
    10_000
}

/// Where a notice shows while Ronnie is in front.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "kebab-case")]
pub enum NotifyStyle {
    /// In the window's corner.
    #[default]
    InApp,
    /// The system's notification.
    System,
    Both,
}

impl NotifyStyle {
    pub fn in_app(self) -> bool {
        matches!(self, Self::InApp | Self::Both)
    }

    pub fn system(self) -> bool {
        matches!(self, Self::System | Self::Both)
    }
}

/// A corner or the middle of an edge of the window.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ToastPosition {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    #[default]
    BottomRight,
}

impl ToastPosition {
    pub const ALL: [ToastPosition; 6] = [Self::TopLeft, Self::TopCenter, Self::TopRight, Self::BottomLeft, Self::BottomCenter, Self::BottomRight];

    pub fn top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopCenter | Self::TopRight)
    }

    /// -1 left, 0 middle, 1 right.
    pub fn side(self) -> i8 {
        match self {
            Self::TopLeft | Self::BottomLeft => -1,
            Self::TopCenter | Self::BottomCenter => 0,
            Self::TopRight | Self::BottomRight => 1,
        }
    }
}

/// Shortcuts the user can change (Settings > Shortcuts).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Shortcuts {
    pub new_tab: Shortcut,
    pub close_pane: Shortcut,
    pub split_right: Shortcut,
    pub split_down: Shortcut,
    /// Searches the focused pane's displayed text.
    pub find_text: Shortcut,
    /// Searches the commands typed in the focused pane.
    pub find_commands: Shortcut,
    pub reopen_tab: Shortcut,
    /// Clears the focused pane's screen and scrollback.
    pub clear_pane: Shortcut,
    pub open_settings: Shortcut,
    /// Switches an SSH tab between its terminal and its file manager.
    pub toggle_files: Shortcut,
    #[serde(default = "default_new_window")]
    pub new_window: Shortcut,
    #[serde(default = "default_toggle_sidebar")]
    pub toggle_sidebar: Shortcut,
    /// Dictation to Claude: pressed, listens until "stop micro"; held down, until let go of.
    #[serde(default = "default_dictate")]
    pub dictate: Shortcut,
    /// Shows or hides the notes beside the terminals.
    #[serde(default = "default_toggle_notes")]
    pub toggle_notes: Shortcut,
    /// Outside macOS: Ctrl+C copies the selection (with none, it still interrupts) and Ctrl+V pastes,
    /// as well as Ctrl+Shift+C / V.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plain_clipboard: bool,
    /// The size of the whole interface: bigger, smaller, back to normal.
    #[serde(default = "default_zoom_in")]
    pub zoom_in: Shortcut,
    #[serde(default = "default_zoom_out")]
    pub zoom_out: Shortcut,
    #[serde(default = "default_zoom_reset")]
    pub zoom_reset: Shortcut,
    /// The terminals' text only: bigger, smaller, back to normal.
    #[serde(default = "default_text_bigger")]
    pub text_bigger: Shortcut,
    #[serde(default = "default_text_smaller")]
    pub text_smaller: Shortcut,
    #[serde(default = "default_text_reset")]
    pub text_reset: Shortcut,
    /// The focused pane alone over the whole tab, and back to the panes shared.
    #[serde(default = "default_zoom_pane")]
    pub zoom_pane: Shortcut,
    /// The modifier that turns the wheel into the interface zoom.
    #[serde(default)]
    pub zoom_wheel: ZoomWheel,
    /// The one that turns it into the terminals' text size.
    #[serde(default = "default_text_wheel")]
    pub text_wheel: ZoomWheel,
}

/// The zoom's modifier: Cmd on macOS, Ctrl elsewhere (Ctrl + / - aren't the shell's); Alt with it
/// for the terminals' text.
fn zoom_key(text: bool, key: &str) -> Shortcut {
    let base = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
    Shortcut(if text { format!("{base}+Alt+{key}") } else { format!("{base}+{key}") })
}

fn default_zoom_in() -> Shortcut {
    zoom_key(false, "Plus")
}

fn default_zoom_out() -> Shortcut {
    zoom_key(false, "Minus")
}

fn default_zoom_reset() -> Shortcut {
    zoom_key(false, "0")
}

fn default_text_bigger() -> Shortcut {
    zoom_key(true, "Plus")
}

fn default_text_smaller() -> Shortcut {
    zoom_key(true, "Minus")
}

fn default_text_reset() -> Shortcut {
    zoom_key(true, "0")
}

/// ⌘ ⇧ Enter as in iTerm2; elsewhere Ctrl+Shift+Enter (taken before the terminal sees it).
fn default_zoom_pane() -> Shortcut {
    Shortcut(if cfg!(target_os = "macos") { "Cmd+Shift+Enter" } else { "Ctrl+Shift+Enter" }.into())
}

fn default_text_wheel() -> ZoomWheel {
    ZoomWheel::Alt
}

/// What, held with the wheel, zooms the interface.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ZoomWheel {
    /// Cmd on macOS, Ctrl elsewhere.
    #[default]
    Command,
    Alt,
    Off,
}

impl ZoomWheel {
    pub const ALL: [ZoomWheel; 3] = [Self::Command, Self::Alt, Self::Off];

    /// Held right now, alone: `command` is Cmd on macOS, Ctrl elsewhere.
    pub fn held(self, command: bool, ctrl: bool, alt: bool, shift: bool) -> bool {
        match self {
            Self::Command => command && !alt && !shift,
            Self::Alt => alt && !command && !ctrl && !shift,
            Self::Off => false,
        }
    }
}

fn default_toggle_notes() -> Shortcut {
    Shortcut(if cfg!(target_os = "macos") { "Cmd+Shift+N" } else { "Ctrl+Alt+N" }.into())
}

fn default_dictate() -> Shortcut {
    Shortcut(if cfg!(target_os = "macos") { "Alt+Space" } else { "Ctrl+Shift+Space" }.into())
}

fn default_toggle_sidebar() -> Shortcut {
    Shortcut::command('B')
}

fn default_new_window() -> Shortcut {
    Shortcut::command('N')
}

impl Default for Shortcuts {
    fn default() -> Self {
        let mac = cfg!(target_os = "macos");
        Self {
            new_tab: Shortcut::command('T'),
            close_pane: Shortcut::command('W'),
            split_right: Shortcut::command('D'),
            split_down: Shortcut(if mac { "Cmd+Shift+D" } else { "Ctrl+Shift+E" }.into()),
            find_text: Shortcut::command('F'),
            find_commands: Shortcut::command('R'),
            reopen_tab: Shortcut(if mac { "Cmd+Shift+T" } else { "Ctrl+Alt+Shift+T" }.into()),
            clear_pane: Shortcut::command('K'),
            open_settings: Shortcut::command('P'),
            toggle_files: Shortcut::command('E'),
            new_window: default_new_window(),
            toggle_sidebar: default_toggle_sidebar(),
            dictate: default_dictate(),
            toggle_notes: default_toggle_notes(),
            plain_clipboard: false,
            zoom_in: default_zoom_in(),
            zoom_out: default_zoom_out(),
            zoom_reset: default_zoom_reset(),
            text_bigger: default_text_bigger(),
            text_smaller: default_text_smaller(),
            text_reset: default_text_reset(),
            zoom_pane: default_zoom_pane(),
            zoom_wheel: ZoomWheel::default(),
            text_wheel: default_text_wheel(),
        }
    }
}

/// A keyboard shortcut, stored as text: "Cmd+K", "Ctrl+Shift+K", "Alt+F2"...
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(transparent)]
pub struct Shortcut(pub String);

impl Shortcut {
    /// `key` with the app's usual modifier: Cmd on macOS, Ctrl+Shift elsewhere (plain Ctrl keys belong
    /// to the shell).
    pub fn command(key: char) -> Self {
        Self(if cfg!(target_os = "macos") { format!("Cmd+{key}") } else { format!("Ctrl+Shift+{key}") })
    }

    /// The shortcut held `modifiers` + `key` (its name, as `Chord::key`) just typed.
    pub fn typed(cmd: bool, ctrl: bool, alt: bool, shift: bool, key: &str) -> Self {
        let mut parts = Vec::new();
        if cmd {
            parts.push("Cmd");
        }
        if ctrl {
            parts.push("Ctrl");
        }
        if alt {
            parts.push("Alt");
        }
        if shift {
            parts.push("Shift");
        }
        parts.push(key);
        Self(parts.join("+"))
    }

    /// The modifiers and the key, read from the text; `None` for an unknown modifier or no key. The key
    /// is kept as written: each toolkit reads its name.
    pub fn chord(&self) -> Option<Chord> {
        let mut parts: Vec<&str> = self.0.split('+').map(str::trim).collect();
        // "+" itself as the key: "Cmd++".
        if self.0.ends_with("++") {
            parts.truncate(parts.len().saturating_sub(2));
            parts.push("+");
        }
        let key = parts.pop().filter(|k| !k.is_empty())?.to_owned();
        let mut chord = Chord { cmd: false, ctrl: false, alt: false, shift: false, key };
        for part in parts {
            match part.to_ascii_lowercase().as_str() {
                "cmd" | "command" | "super" => chord.cmd = true,
                "ctrl" | "control" => chord.ctrl = true,
                "alt" | "option" => chord.alt = true,
                "shift" => chord.shift = true,
                _ => return None,
            }
        }
        Some(chord)
    }

    /// As shown in the interface: "⌘ K" on macOS, "Ctrl+Shift+K" elsewhere.
    pub fn label(&self) -> String {
        if !cfg!(target_os = "macos") {
            return self.0.clone();
        }
        let Some(c) = self.chord() else { return self.0.clone() };
        // Keys spaced apart ("⇧ ⌘ K"): stuck together they are hard to read.
        let mut keys: Vec<&str> = [(c.ctrl, "⌃"), (c.alt, "⌥"), (c.shift, "⇧"), (c.cmd, "⌘")].into_iter().filter(|(on, _)| *on).map(|(_, s)| s).collect();
        keys.push(c.symbol());
        keys.join(" ")
    }
}

/// A shortcut read: the modifiers held (`cmd` is the ⌘ key, also on macOS only) and the key's name
/// ("K", "F2", "Plus", "Enter", "Up"…, or the character itself: "+", ",").
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Chord {
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: String,
}

impl Chord {
    /// The key as shown: arrows and punctuation as symbols, the others by their name.
    pub fn symbol(&self) -> &str {
        match self.key.as_str() {
            "⏷" | "ArrowDown" | "Down" => "⏷",
            "⏴" | "ArrowLeft" | "Left" => "⏴",
            "⏵" | "ArrowRight" | "Right" => "⏵",
            "⏶" | "ArrowUp" | "Up" => "⏶",
            ":" | "Colon" => ":",
            "," | "Comma" | "NumpadComma" => ",",
            "-" | "−" | "Minus" | "NumpadSubtract" => "−",
            "." | "Period" | "NumpadDecimal" => ".",
            "+" | "Plus" | "NumpadAdd" => "+",
            "=" | "Equal" | "Equals" | "NumpadEqual" => "=",
            ";" | "Semicolon" => ";",
            "\\" | "Backslash" => "\\",
            "/" | "Slash" | "NumpadDivide" => "/",
            "|" | "Pipe" => "|",
            "?" | "Questionmark" => "?",
            "!" | "Exclamationmark" => "!",
            "[" | "OpenBracket" | "BracketLeft" => "[",
            "]" | "CloseBracket" | "BracketRight" => "]",
            "{" | "OpenCurlyBracket" => "{",
            "}" | "CloseCurlyBracket" => "}",
            "`" | "Backtick" | "Backquote" | "Grave" => "`",
            other => other,
        }
    }
}

fn default_mono_font() -> String {
    "JetBrains Mono".to_owned()
}

fn default_wallpaper() -> String {
    "aurore".to_owned()
}

fn default_true() -> bool {
    true
}

fn default_theme() -> String {
    crate::theme::DEFAULT_THEME.to_owned()
}

/// How the Obsidienne theme shows a tab's panes.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// The one in focus in front, the others behind it.
    #[default]
    Pile,
    /// All of them in an arc, seen from a little further.
    Gallery,
    /// Side by side, as split.
    Grid,
}

impl Default for Settings {
    fn default() -> Self {
        Self { language: Lang::default(), theme: default_theme(), show_cwd: true, auto_update: true, shortcuts: Shortcuts::default(), clipboard_from_programs: true, font_size: default_font_size(), scrollback: default_scrollback(), ui_zoom: default_zoom(), notify_commands: true, notify_after: default_notify_after(), toast_position: ToastPosition::default(), notify_style: NotifyStyle::default(), sidebar_folded: false, local_collapsed: false, ssh_collapsed: false, db_collapsed: false, path_suggestions: true, restore_scrollback: true, metal_guard: true, db_confirm_changes: true, confirm_close_busy: true, splash: true, trail: None, pointer: None, desktop_fx: DesktopFx::default(), sheep: true, home_tips: true, resources_panel: true, stage: Stage::Pile, tour_version: 0, home_hosts: true, home_databases: true, claude_usage: true, server_health: true, claude_statusline: true, claude_notify: true, claude_context: true, claude_worklog: false, teams_claude: false, outlook_claude: false, claude_account: String::new(), assistant_account: String::new(), claude_worklog_asked: false, theme_music: true, christmas_worn: 0, theme_before_christmas: None, christmas_motion: true, keep_active: KeepActive::default(), subsonic: Subsonic::default(), notes_collapsed: false, sidebar_category: Category::Local, hidden_categories: Vec::new(), pane_bar_hidden: Vec::new(), category_order: Vec::new(), header_order: Vec::new(), files_root: None, files_width: default_files_width(), island_width: default_island_width(), bar_arrows: true, node_default: None, mail_port: default_mail_port(), mail_running: false, projects_port: default_projects_port(), projects_dir: None, auto_backup: AutoBackup::default(), recap: Recap::default(), knock: Knock::default(), projects_sort: Default::default(), projects_grouping: Default::default(), projects_folded: Default::default(), track_profiles: Default::default(), track_selected: None, wallpaper: default_wallpaper(), ui_font: String::new(), mono_font: default_mono_font() }
    }
}

/// A published build (made by scripts/package.sh). Builds made locally are "dev" builds: they keep
/// their config apart, so that trying a change never touches the installed app's profiles.
pub const OFFICIAL: bool = option_env!("RONNIE_OFFICIAL").is_some();

pub fn config_dir() -> Option<PathBuf> {
    // RONNIE_CONFIG_DIR runs an instance with separate profiles and session (handy for testing).
    if let Some(dir) = std::env::var_os("RONNIE_CONFIG_DIR") {
        return Some(dir.into());
    }
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let official = official_dir()?;
        if OFFICIAL {
            return Some(official);
        }
        let dev = directories::ProjectDirs::from("", "", "ronnie-dev")?.config_dir().to_path_buf();
        // The first dev run starts from a copy of the installed app's data.
        if !dev.exists() && official.is_dir() {
            let _ = copy_dir(&official, &dev);
        }
        Some(dev)
    })
    .clone()
}

/// Empties Ronnie's config directory (the instance lock, the Node.js versions and the modules excepted). Nothing is deleted: the files move
/// to a sibling "<dir>-backup-<time>" directory, returned, in case the reset was a mistake.
pub fn erase_all() -> std::io::Result<Option<PathBuf>> {
    let Some(dir) = config_dir() else { return Ok(None) };
    erase_all_in(&dir).map(Some)
}

/// `erase_all` in `dir`: everything moved to a backup folder beside it, given.
fn erase_all_in(dir: &Path) -> std::io::Result<PathBuf> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let name = format!("{}-backup-{stamp}", dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "ronnie".into()));
    let backup = dir.with_file_name(name);
    create_private_dir(&backup)?;
    for entry in fs::read_dir(dir)?.flatten() {
        // The Node.js versions and the modules installed are tools, not configuration: they stay.
        if entry.file_name() == "instance.lock" || entry.file_name() == "node" || entry.file_name() == "modules" {
            continue;
        }
        fs::rename(entry.path(), backup.join(entry.file_name()))?;
    }
    Ok(backup)
}

/// Copies `from` into `to` (files and subdirectories), skipping the instance lock, the Node.js
/// versions (hundreds of MB each, with symbolic links a copy would break) and the modules.
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)?.flatten() {
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        if entry.file_name() == "instance.lock" || entry.file_name() == "node" || entry.file_name() == "modules" {
            continue;
        }
        if src.is_dir() {
            copy_dir(&src, &dst)?;
        } else {
            fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// The published app's config directory.
pub fn official_dir() -> Option<PathBuf> {
    let dir = directories::ProjectDirs::from("", "", "ronnie")?.config_dir().to_path_buf();
    // The app used to be called bipbip: carry its profiles and session over.
    if !dir.exists() {
        if let Some(old) = directories::ProjectDirs::from("", "", "bipbip").map(|d| d.config_dir().to_path_buf()).filter(|d| d.is_dir()) {
            let _ = std::fs::rename(old, &dir);
        }
    }
    Some(dir)
}

/// Locks the config directory for this instance. Returns the lock to keep while running, or None when
/// another Ronnie already holds it: two instances writing the same files would undo each other's
/// changes. When the lock can't be checked at all, the instance behaves as the only one.
pub fn lock_instance() -> Result<Option<fs::File>, ()> {
    let Some(dir) = config_dir() else { return Ok(None) };
    let _ = create_private_dir(&dir);
    let Ok(file) = fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("instance.lock")) else { return Ok(None) };
    // An instance that just relaunched this one (update, reset) may still be quitting: wait for it.
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(2500);
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(fs::TryLockError::WouldBlock) => return Err(()),
            Err(_) => return Ok(None),
        }
    }
}

pub fn session_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("session.json"))
}

/// Reads a JSON file; a missing file gives the default value.
pub fn load<T: for<'de> Deserialize<'de> + Default>(path: Option<PathBuf>) -> Result<T> {
    let Some(path) = path else { return Ok(T::default()) };
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| format!("reading {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// Writes JSON atomically (temp file flushed to disk, then renamed), readable by the user only: a crash
/// or a power cut never leaves a truncated file, and other accounts can't read hosts or commands.
pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    use std::io::Write as _;
    if let Some(dir) = path.parent() {
        create_private_dir(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp).with_context(|| format!("writing {}", tmp.display()))?;
    file.write_all(&serde_json::to_vec_pretty(value)?)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))?;
    // The rename itself survives a power cut once the directory is flushed too.
    #[cfg(unix)]
    if let Some(dir) = path.parent().and_then(|d| fs::File::open(d).ok()) {
        let _ = dir.sync_all();
    }
    Ok(())
}

/// Saves the config, first keeping the previous file as config.json.bak (at most once a day, so the
/// backup is a known good state rather than the last few seconds).
pub fn save_config_file(path: &Path, config: &Config) -> Result<()> {
    let backup = path.with_extension("json.bak");
    let stale = modified(&backup).is_none_or(|t| t.elapsed().is_ok_and(|age| age.as_secs() > 24 * 3600));
    if stale && path.exists() {
        let _ = fs::copy(path, &backup);
    }
    let value: serde_json::Value = serde_json::from_str(&config.to_json())?;
    save(path, &value)?;
    Ok(())
}

/// Creates `dir` (and its parents) accessible by the user only.
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    if dir.is_dir() {
        // Also tightens folders made by older versions (or copies) with default permissions.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if fs::metadata(dir).is_ok_and(|m| m.permissions().mode() & 0o077 != 0) {
                let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
            }
        }
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Reads session.json. A file that can't be read is kept aside as session.json.bad-<time> (rather than
/// overwritten by the next save) and the reason returned, to be shown.
pub fn load_session() -> (Session, Option<String>) {
    let Some(path) = session_path() else { return (Session::default(), None) };
    match load::<Session>(Some(path.clone())) {
        Ok(session) => (session, None),
        Err(e) => {
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let aside = path.with_extension(format!("json.bad-{stamp}"));
            let _ = fs::rename(&path, &aside);
            (Session::default(), Some(format!("{e:#} → {}", aside.display())))
        }
    }
}

/// Colors are stored as "#rrggbb".
pub(crate) mod hex_color {
    use ecolor::Color32;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(color: &Option<Color32>, s: S) -> Result<S::Ok, S::Error> {
        match color {
            Some(c) => s.serialize_str(&format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Color32>, D::Error> {
        let Some(s) = Option::<String>::deserialize(d)? else { return Ok(None) };
        let hex = s.trim_start_matches('#');
        let v = u32::from_str_radix(hex, 16).map_err(serde::de::Error::custom)?;
        if hex.len() != 6 {
            return Err(serde::de::Error::custom(format!("invalid color: {s}")));
        }
        Ok(Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_header_parts() {
        use HeaderPart::*;
        assert_eq!(HeaderPart::ordered(&[Search]), vec![Search, Claude, Dock, Status]);
        // From the left: after the target; from the right: before it.
        assert_eq!(HeaderPart::moved(&[], Claude, Search), vec![Dock, Search, Claude, Status]);
        assert_eq!(HeaderPart::moved(&[], Status, Dock), vec![Claude, Status, Dock, Search]);
        assert_eq!(HeaderPart::moved(&[], Dock, Dock), vec![Claude, Dock, Search, Status]);
    }

    #[test]
    fn sorts_profiles_into_local_groups() {
        let (p, h) = (Uuid::new_v4(), Uuid::new_v4());
        let mut config = Config::default();
        config.profiles.push(Profile { id: p, tab: TabState::default(), commands: Vec::new(), extra: Default::default() });
        let mut host = crate::ssh::SshHost::new();
        host.id = h;
        config.ssh.push(host);
        let mut only_profiles = Group::new("Caplaser", GroupKind::Ssh);
        only_profiles.items.push(p);
        let mut ssh_group = Group::new("Serveurs", GroupKind::Ssh);
        ssh_group.items.push(h);
        config.groups = vec![only_profiles, ssh_group];
        config.normalize();
        assert!(config.groups[0].local && config.groups[0].items == [p]);
        assert!(!config.groups[1].local && config.groups[1].items == [h]);
    }

    #[test]
    fn keeps_databases_in_their_groups() {
        let (h, d) = (Uuid::new_v4(), Uuid::new_v4());
        let mut config = Config::default();
        let mut host = crate::ssh::SshHost::new();
        host.id = h;
        config.ssh.push(host);
        let mut db = DbConnection::new();
        db.id = d;
        config.databases.push(db);
        let mut dbs = Group::new("Prod", GroupKind::Databases);
        dbs.items = vec![d, h];
        config.groups = vec![dbs];
        config.normalize();
        // The host doesn't belong there: it leaves the group.
        assert_eq!(config.groups[0].kind(), GroupKind::Databases);
        assert_eq!(config.groups[0].items, [d]);
        assert_eq!(config.ungrouped, [h]);
        let json = config.to_json();
        assert_eq!(Config::from_json(&json).unwrap().groups[0].kind(), GroupKind::Databases);
    }

    #[test]
    fn keeps_subgroups_sound() {
        let mut config = Config::default();
        let mut a = Group::new("A", GroupKind::Ssh);
        let mut b = Group::new("B", GroupKind::Ssh);
        let mut c = Group::new("C", GroupKind::Databases);
        b.parent = Some(a.id);
        c.parent = Some(a.id);
        // A cycle: A in B, B in A.
        a.parent = Some(b.id);
        config.groups = vec![a, b, c];
        config.normalize();
        // A database group can't sit in an SSH one; the cycle is broken.
        assert_eq!(config.groups[2].parent, None);
        assert!(config.groups[0].parent.is_none() || config.groups[1].parent.is_none());
        let (a, b) = (config.groups[0].id, config.groups[1].id);
        if config.groups[1].parent == Some(a) {
            assert_eq!(config.group_depth(b), 1);
            assert_eq!(config.group_and_subgroups(a), [a, b]);
        }
        let json = config.to_json();
        assert_eq!(Config::from_json(&json).unwrap().groups, config.groups);
    }

    #[test]
    fn erases_everything_but_the_lock() {
        let dir = std::env::temp_dir().join(format!("ronnie-erase-{}", std::process::id()));
        fs::create_dir_all(dir.join("history")).unwrap();
        for f in ["config.json", "session.json", "instance.lock", "history/abc"] {
            fs::write(dir.join(f), b"x").unwrap();
        }
        // On the folder itself: RONNIE_CONFIG_DIR is set by other tests running alongside, which would
        // write in it or point this one elsewhere.
        let backup = erase_all_in(&dir).unwrap();
        let left: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, ["instance.lock"]);
        assert!(backup.join("config.json").exists() && backup.join("history/abc").exists(), "moved aside, not deleted");
        fs::remove_dir_all(&dir).unwrap();
        fs::remove_dir_all(&backup).unwrap();
    }

    #[test]
    fn sets_aside_unreadable_entries() {
        let json = r#"{"language":"klingon","profiles":[{"id":"11111111-1111-4111-8111-111111111111","name":"A","layout":{"type":"pane"}},{"id":"nope","layout":{"type":"hexagon"}}]}"#;
        let config = Config::from_json(json).unwrap();
        assert_eq!(config.settings.language, Lang::default());
        assert_eq!(config.profiles.len(), 1);
        assert!(config.to_json().contains("\"unreadable_profiles\""), "the bad entry is kept");
    }

    #[test]
    fn takes_up_the_old_trails_pointers_and_screens() {
        // The wand over the screen, the bills switched on, the sparks off.
        let json = r#"{"theme":"ronnie-metal","cursor_trail":false,"money_trail":true,"desktop_fx":{"wand":true,"horde":false,"gerard":false}}"#;
        let s = Config::from_json(json).unwrap().settings;
        assert_eq!((s.trail, s.pointer, s.desktop_fx.on), (Some(Trail::Bills), Some(Pointer::Wand), true));
        // Métal's arrow switched off, nothing outside Ronnie.
        let json = r#"{"theme":"ronnie-metal","theme_pointers":{"metal":false},"desktop_fx":{"horde":false,"gerard":false}}"#;
        let config = Config::from_json(json).unwrap();
        assert_eq!((config.settings.trail, config.settings.pointer, config.settings.desktop_fx.on), (None, Some(Pointer::System), false));
        assert!(!config.to_json().contains("theme_pointers"));
        // Never set: the theme's own pointer, outside Ronnie.
        let s = Config::from_json(r#"{"theme":"gryffondor"}"#).unwrap().settings;
        assert_eq!((s.trail, s.pointer, s.desktop_fx.on), (None, None, true));
    }

    #[test]
    fn keeps_unknown_fields() {
        let json = r#"{"theme":"ronnie","future":1,"profiles":[{"id":"11111111-1111-4111-8111-111111111111","name":"A","layout":{"type":"pane"},"later":true}]}"#;
        let config = Config::from_json(json).unwrap();
        assert_eq!(config.settings.theme, "ronnie");
        assert!(!config.extra.contains_key("theme"), "known settings are not duplicated");
        let out = config.to_json();
        assert!(out.contains("\"future\": 1") && out.contains("\"later\": true"), "{out}");
        assert_eq!(out.matches("\"theme\"").count(), 1, "{out}");
    }

    #[test]
    fn parses_shortcuts() {
        let k = Shortcut("Cmd+Shift+K".into()).chord().unwrap();
        assert!(k.cmd && k.shift && !k.ctrl && !k.alt);
        assert_eq!(k.key, "K");
        let typed = Shortcut::typed(false, true, true, false, "F2");
        assert_eq!(typed.0, "Ctrl+Alt+F2");
        assert_eq!(typed.chord().unwrap().key, "F2");
        assert!(Shortcut("Hyper+K".into()).chord().is_none());
        let plus = Shortcut("Cmd++".into()).chord().unwrap();
        assert!(plus.cmd && plus.symbol() == "+");
        assert_eq!(Shortcut("Cmd+Shift+Up".into()).chord().unwrap().symbol(), "⏶");
    }

    #[test]
    fn session_keeps_other_windows() {
        // A session from before windows existed still reads.
        let old: Session = serde_json::from_str(r#"{"tabs":[],"active":0}"#).unwrap();
        assert!(old.windows.is_empty());
        let w = WindowState { x: 10.0, y: 20.0, width: 800.0, height: 600.0, maximized: false, fullscreen: false };
        let session = Session { windows: vec![SessionWindow { tabs: Vec::new(), active: 0, window: Some(w) }], ..Default::default() };
        let back: Session = serde_json::from_str(&serde_json::to_string(&session).unwrap()).unwrap();
        assert_eq!(back, session);
    }

    #[test]
    fn profile_round_trip() {
        let p = Profile {
            id: Uuid::new_v4(),
            tab: TabState {
                name: Some("Projet".into()),
                color: Some(Color32::from_rgb(0xf7, 0x76, 0x8e)),
                layout: Layout::Split {
                    axis: Axis::Horizontal,
                    ratio: 0.3,
                    a: Box::new(Layout::Pane { cwd: Some("/tmp".into()), history: Some(Uuid::new_v4()), name: Some("api".into()), startup: Some("cd /tmp\nnpm run dev".into()), node: Some("v22.11.0".into()) }),
                    b: Box::new(Layout::Pane { cwd: None, history: None, name: None, startup: None, node: None }),
                },
                focused: 1,
                root: Some("/tmp/projet".into()),
            },
            commands: vec!["npm run dev".into()],
            extra: Default::default(),
        };
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains("\"color\":\"#f7768e\""), "{json}");
        assert_eq!(serde_json::from_str::<Profile>(&json).unwrap(), p);
    }

    /// What the games and the chat kept is dropped when the config is read.
    #[test]
    fn the_games_leftovers_are_dropped() {
        let text = r#"{"jurassic_unlocked": true, "typing_scores": [], "talk_read": {"a": 1}, "rewards_seal": "x", "show_cwd": false}"#;
        let back = Config::from_json(text).unwrap();
        assert!(!back.settings.show_cwd);
        let json = back.to_json();
        assert!(!json.contains("jurassic_unlocked") && !json.contains("talk_read") && !json.contains("rewards_seal"), "{json}");
    }
}

/// A shortcut that can be changed in the settings.
#[derive(Clone, Copy, PartialEq)]
pub enum ShortcutAction {
    NewTab,
    ClosePane,
    SplitRight,
    SplitDown,
    FindText,
    FindCommands,
    ReopenTab,
    ClearPane,
    OpenSettings,
    ToggleFiles,
    NewWindow,
    ToggleSidebar,
    ToggleNotes,
    Dictate,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    TextBigger,
    TextSmaller,
    TextReset,
    ZoomPane,
}

impl ShortcutAction {
    pub const ALL: [ShortcutAction; 21] = [
        Self::NewTab,
        Self::ClosePane,
        Self::SplitRight,
        Self::SplitDown,
        Self::FindText,
        Self::FindCommands,
        Self::ReopenTab,
        Self::ClearPane,
        Self::OpenSettings,
        Self::ToggleFiles,
        Self::NewWindow,
        Self::ToggleSidebar,
        Self::ToggleNotes,
        Self::Dictate,
        Self::ZoomIn,
        Self::ZoomOut,
        Self::ZoomReset,
        Self::TextBigger,
        Self::TextSmaller,
        Self::TextReset,
        Self::ZoomPane,
    ];

    pub fn label(self, t: &crate::i18n::Strings) -> &'static str {
        match self {
            Self::NewTab => t.shortcut_new_tab,
            Self::ClosePane => t.shortcut_close_pane,
            Self::SplitRight => t.shortcut_split_right,
            Self::SplitDown => t.shortcut_split_down,
            Self::FindText => t.shortcut_find_text,
            Self::FindCommands => t.history_search,
            Self::ReopenTab => t.shortcut_reopen,
            Self::ClearPane => t.shortcut_clear_pane,
            Self::OpenSettings => t.shortcut_open_settings,
            Self::ToggleFiles => t.shortcut_toggle_files,
            Self::NewWindow => t.new_window,
            Self::ToggleSidebar => t.toggle_sidebar,
            Self::ToggleNotes => t.notes_toggle,
            Self::Dictate => t.shortcut_dictate,
            Self::ZoomIn => t.shortcut_zoom_in,
            Self::ZoomOut => t.shortcut_zoom_out,
            Self::ZoomReset => t.shortcut_zoom_reset,
            Self::TextBigger => t.shortcut_text_bigger,
            Self::TextSmaller => t.shortcut_text_smaller,
            Self::TextReset => t.shortcut_text_reset,
            Self::ZoomPane => t.shortcut_zoom_pane,
        }
    }

    pub fn get(self, s: &Shortcuts) -> &Shortcut {
        match self {
            Self::NewTab => &s.new_tab,
            Self::ClosePane => &s.close_pane,
            Self::SplitRight => &s.split_right,
            Self::SplitDown => &s.split_down,
            Self::FindText => &s.find_text,
            Self::FindCommands => &s.find_commands,
            Self::ReopenTab => &s.reopen_tab,
            Self::ClearPane => &s.clear_pane,
            Self::OpenSettings => &s.open_settings,
            Self::ToggleFiles => &s.toggle_files,
            Self::NewWindow => &s.new_window,
            Self::ToggleSidebar => &s.toggle_sidebar,
            Self::ToggleNotes => &s.toggle_notes,
            Self::Dictate => &s.dictate,
            Self::ZoomIn => &s.zoom_in,
            Self::ZoomOut => &s.zoom_out,
            Self::ZoomReset => &s.zoom_reset,
            Self::TextBigger => &s.text_bigger,
            Self::TextSmaller => &s.text_smaller,
            Self::TextReset => &s.text_reset,
            Self::ZoomPane => &s.zoom_pane,
        }
    }

    pub fn get_mut(self, s: &mut Shortcuts) -> &mut Shortcut {
        match self {
            Self::NewTab => &mut s.new_tab,
            Self::ClosePane => &mut s.close_pane,
            Self::SplitRight => &mut s.split_right,
            Self::SplitDown => &mut s.split_down,
            Self::FindText => &mut s.find_text,
            Self::FindCommands => &mut s.find_commands,
            Self::ReopenTab => &mut s.reopen_tab,
            Self::ClearPane => &mut s.clear_pane,
            Self::OpenSettings => &mut s.open_settings,
            Self::ToggleFiles => &mut s.toggle_files,
            Self::NewWindow => &mut s.new_window,
            Self::ToggleSidebar => &mut s.toggle_sidebar,
            Self::ToggleNotes => &mut s.toggle_notes,
            Self::Dictate => &mut s.dictate,
            Self::ZoomIn => &mut s.zoom_in,
            Self::ZoomOut => &mut s.zoom_out,
            Self::ZoomReset => &mut s.zoom_reset,
            Self::TextBigger => &mut s.text_bigger,
            Self::TextSmaller => &mut s.text_smaller,
            Self::TextReset => &mut s.text_reset,
            Self::ZoomPane => &mut s.zoom_pane,
        }
    }
}

