//! The file manager of an SSH tab, FileZilla style: the tab switches from its terminal to this computer
//! on the left and the server on the right, transfers by double click, menu or drag and drop (from the
//! other side, from the Finder, out to the Finder), a queue with progress at the bottom, and the dialogs
//! (rename, new, move / copy to, permissions, names already taken). What it does is files/; egui's
//! drawing of it is app/files.rs.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, ClickEvent, Context, Entity, ExternalPaths, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, SharedString, Subscription, UniformListScrollHandle, Window, canvas, div,
    prelude::*, px, relative, uniform_list,
};

use super::panebar::{Entry, Menu, PaneAction};
use super::{Shell, glass_panel, with_alpha_hsla};
use crate::files::perms::{PermEdit, Scope, Tri};
use crate::files::search::{Hit, State as SearchState};
use crate::files::{self, Dialog, FileManager, Kind, Open, OpenWith, Outcome, Side, SortBy, Status, TransferState};
use crate::i18n::Strings;
use crate::ui::Look;
use crate::ui::colors::{self, Glass};
use crate::ui::field::{Field, FieldEvent};
use crate::ui::icons::icon;

const ROW_H: f32 = 24.;
const HIT_H: f32 = 22.;
const HIT_TEXT_H: f32 = 40.;
const QUEUE_ROW_H: f32 = 26.;

/// Rows dragged from a side of the file manager.
#[derive(Clone)]
pub(super) struct FilesDrag {
    key: u64,
    side: Side,
    names: Vec<String>,
}

/// What the file manager's menus ask.
#[derive(Clone)]
pub(super) enum FilesAct {
    Transfer(Side),
    Edit(Side, String),
    View(Side, String),
    /// Opened watched (like `tail -f`).
    Watch(Side, String),
    Open(Side, String, OpenWith),
    Go(Side, String),
    Rename(Side, String),
    MoveTo(Side, bool),
    Compress(Side),
    Extract(Side),
    Duplicate(Side),
    /// ⌘ C (false) / ⌘ X (true).
    Clip(Side, bool),
    Paste(Side),
    Permissions(Side),
    NewFile(Side),
    NewFolder(Side),
    Sizes(Side),
    CopyPath(String),
    Reveal(String),
    Delete(Side),
    Refresh(Side),
    HitOpen(Side, Hit),
    HitReveal(Side, Hit),
}

/// A divider being dragged: between the sides, or over the queue.
#[derive(Clone, Copy)]
pub(super) enum FilesResize {
    Split,
    Queue { y: f32, from: f32 },
}

/// The file manager of a tab, and what its drawing keeps.
pub(super) struct FilesView {
    pub(super) key: u64,
    pub(super) fm: Box<FileManager>,
    paths: [Entity<Field>; 2],
    /// The folder each path field was last set to.
    shown: [String; 2],
    /// Path completion: the suggestion picked with the arrows, and whether they were used.
    completion: [(usize, bool); 2],
    searches: [Option<Entity<Field>>; 2],
    lists: [UniformListScrollHandle; 2],
    hits: [UniformListScrollHandle; 2],
    queue: UniformListScrollHandle,
    /// The queue's length when last drawn: a new line scrolls it down.
    queue_len: usize,
    /// The field of the dialog open (name, folder, octal value), and what it was made for.
    dialog_field: Option<Entity<Field>>,
    dialog_for: Option<String>,
    /// A selection rectangle: its side and the row it started on (the number of rows: below them).
    marquee: Option<(Side, usize)>,
    pub(super) resize: Option<FilesResize>,
    /// Where the sides are, for the divider.
    body: Rc<Cell<Bounds<Pixels>>>,
    /// The viewer of a big file, or the preview of images, in the panels' place.
    pub(super) preview: Option<super::fileviews::Preview>,
    _subs: Vec<Subscription>,
}

fn ix(side: Side) -> usize {
    match side {
        Side::Local => 0,
        Side::Remote => 1,
    }
}

const SIDES: [Side; 2] = [Side::Local, Side::Remote];

impl Shell {
    fn files_mut(&mut self, key: u64) -> Option<&mut FilesView> {
        self.tabs.iter_mut().filter_map(|t| t.files.as_mut()).find(|f| f.key == key)
    }

    /// The file manager whose dialog is answered: the island tree's when it asks, else the tab's in front.
    fn dialog_view(&mut self) -> Option<&mut FilesView> {
        if self.tree.ops.as_ref().is_some_and(|v| v.fm.dialog.is_some()) {
            return self.tree.ops.as_deref_mut();
        }
        self.tabs.get_mut(self.active).and_then(|t| t.files.as_mut())
    }

    /// The file manager of the tab in front, when it shows.
    fn shown_files(&mut self) -> Option<&mut FilesView> {
        self.tabs.get_mut(self.active).filter(|t| t.show_files && t.doc.is_none() && !t.show_diff).and_then(|t| t.files.as_mut())
    }

    /// Shows the file manager of SSH tab `index` (connecting it the first time), or its terminal again.
    pub(super) fn toggle_files(&mut self, index: usize, show: bool, window: &mut Window, cx: &mut Context<Self>) {
        // A database tab: its view.
        if self.tabs.get(index).is_some_and(|t| t.db.is_some()) {
            return self.toggle_db(index, show, window, cx);
        }
        // A local tab: its files in the island's tree, from where its terminal in front is (as egui did).
        if self.tabs.get(index).is_some_and(|t| t.ssh.is_none()) {
            if show {
                if let Some(tab) = self.tabs.get_mut(index)
                    && let Some(dir) = tab.panes.get(&tab.focused).and_then(|p| p.read(cx).term.cwd()).filter(|d| d.is_dir())
                {
                    tab.root = Some(dir);
                }
                self.config.settings.sidebar_category = crate::config::Category::Local;
                self.panel = super::tree::Panel::Files;
                self.island_shown = true;
                cx.notify();
            }
            return;
        }
        let Some(host) = self.tabs.get(index).and_then(|t| t.ssh).and_then(|id| self.config.ssh.iter().find(|h| h.id == id)).cloned() else { return };
        if show && self.tabs[index].files.is_none() {
            let view = self.new_files_view(&host, window, cx);
            self.tabs[index].files = Some(view);
        }
        let dir = {
            let tab = &self.tabs[index];
            tab.panes.get(&tab.focused).and_then(|p| p.read(cx).term.reported_cwd())
        };
        let tab = &mut self.tabs[index];
        tab.show_files = show;
        if show {
            tab.doc = None;
            tab.show_diff = false;
            // The server side opens where the terminal is (when its shell tells).
            if let Some(view) = &mut tab.files {
                view.fm.follow_terminal(dir);
            }
            window.focus(&self.focus);
        } else {
            self.focus_pane(window, cx);
        }
        cx.notify();
    }

    fn new_files_view(&mut self, host: &crate::ssh::SshHost, window: &mut Window, cx: &mut Context<Self>) -> FilesView {
        let mut fm = Box::new(FileManager::new(host));
        let shared = cx.global::<crate::ui::Shared>();
        fm.connect(&shared.waker, host, &shared.askpass);
        self.files_view_for(fm, window, cx)
    }

    /// The island tree's file manager of this computer, never shown but by its dialogs (see `TreeOp`).
    pub(super) fn new_tree_files(&mut self, root: &str, window: &mut Window, cx: &mut Context<Self>) -> FilesView {
        let fm = Box::new(FileManager::for_tree(root, &cx.global::<crate::ui::Shared>().waker));
        self.files_view_for(fm, window, cx)
    }

    fn files_view_for(&mut self, fm: Box<FileManager>, window: &mut Window, cx: &mut Context<Self>) -> FilesView {
        let t = self.config.settings.language.strings();
        self.files_keys += 1;
        let key = self.files_keys;
        let mut subs = Vec::new();
        let paths = SIDES.map(|side| {
            let field = cx.new(|cx| Field::new(t.files_path_hint, cx).completes_on_tab());
            subs.push(cx.subscribe_in(&field, window, move |this, field, ev: &FieldEvent, window, cx| this.path_event(key, side, field, ev, window, cx)));
            field
        });
        FilesView {
            key,
            fm,
            paths,
            shown: [String::new(), String::new()],
            completion: [(0, false); 2],
            searches: [None, None],
            lists: [UniformListScrollHandle::new(), UniformListScrollHandle::new()],
            hits: [UniformListScrollHandle::new(), UniformListScrollHandle::new()],
            queue: UniformListScrollHandle::new(),
            queue_len: 0,
            dialog_field: None,
            dialog_for: None,
            marquee: None,
            resize: None,
            body: Rc::new(Cell::new(Bounds::default())),
            preview: None,
            _subs: subs,
        }
    }

    /// Reconnects the file manager of tab `index` (the session closed).
    fn files_reconnect(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(host) = self.tabs.get(index).and_then(|t| t.ssh).and_then(|id| self.config.ssh.iter().find(|h| h.id == id)).cloned() else { return };
        let shared = cx.global::<crate::ui::Shared>();
        let (waker, askpass) = (shared.waker.clone(), shared.askpass.clone());
        if let Some(view) = self.tabs[index].files.as_mut() {
            view.fm.connect(&waker, &host, &askpass);
        }
        cx.notify();
    }

    /// Lets every file manager handle its events (transfers go on in background tabs), remembers each
    /// host's folders, and opens what they ask for.
    pub(super) fn poll_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        self.poll_tree_ops(t);
        let mut opens = Vec::new();
        let mut events = Vec::new();
        let waker = cx.global::<crate::ui::Shared>().waker.clone();
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let Some(view) = tab.files.as_mut() else { continue };
            let fm = &mut view.fm;
            fm.poll(t);
            fm.drive_searches(t);
            let (local, remote) = fm.folders();
            if let Some(host) = self.config.ssh.iter_mut().find(|h| Some(h.id) == fm.host) {
                if host.sftp_local.as_deref() != Some(&local) {
                    host.sftp_local = Some(local);
                }
                if remote.is_some() && host.sftp_remote != remote {
                    host.sftp_remote = remote;
                }
            }
            // The path fields follow the panels.
            for side in SIDES {
                let path = fm.panel(side).path.clone();
                if view.shown[ix(side)] != path {
                    view.shown[ix(side)] = path.clone();
                    view.completion[ix(side)] = (0, false);
                    view.paths[ix(side)].update(cx, |f, cx| f.set_text(path, cx));
                }
                // A search asked to take the keyboard.
                if let (Some(search), Some(field)) = (fm.panel(side).search.as_mut(), &view.searches[ix(side)])
                    && std::mem::take(&mut search.focus)
                {
                    window.focus(&field.read(cx).focus.clone());
                }
            }
            view.feed_preview(&waker, window);
            let fm = &mut view.fm;
            opens.extend(std::mem::take(&mut fm.opens).into_iter().map(|o| (index, o)));
            events.extend(std::mem::take(&mut fm.file_events).into_iter().map(|e| (index, e)));
            fm.changes.clear();
        }
        for (index, open) in opens {
            self.files_open(index, open, window, cx);
        }
        for (index, event) in events {
            self.remote_doc_event(index, event, cx);
        }
    }

    /// Opens what a file manager asked: a file in the tab's editor, beside its terminal.
    fn files_open(&mut self, index: usize, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        match open {
            Open::Edit { remote: false, path, line, .. } => {
                self.open_doc_in(index, std::path::Path::new(&path), window, cx);
                if let Some((line, _)) = line {
                    self.doc_go_to(std::path::Path::new(&path), line, cx);
                }
            }
            Open::Edit { remote: true, path, name, line } => self.open_remote_doc(index, &path, &name, line.map(|(l, _)| l), window, cx),
            Open::View { remote, path, name, size, follow } => self.open_viewer(index, remote, path, name, size, follow, window, cx),
            Open::Images { remote, dir, names, index: at } => self.open_images(index, remote, dir, names, at, window, cx),
        }
    }

    // The path fields.

    fn path_event(&mut self, key: u64, side: Side, field: &Entity<Field>, ev: &FieldEvent, window: &mut Window, cx: &mut Context<Self>) {
        let text = field.read(cx).text().to_owned();
        let Some(view) = self.files_mut(key) else { return };
        let i = ix(side);
        match ev {
            FieldEvent::Changed => {
                view.fm.panel(side).path_text = text;
                view.completion[i] = (0, false);
            }
            FieldEvent::Up | FieldEvent::Down | FieldEvent::Tab => {
                let (_, suggestions) = view.fm.path_suggestions(side);
                let n = suggestions.len();
                if n == 0 {
                    return;
                }
                let (sel, touched) = &mut view.completion[i];
                match ev {
                    FieldEvent::Down => (*sel, *touched) = ((*sel + 1) % n, true),
                    FieldEvent::Up => (*sel, *touched) = ((*sel + n - 1) % n, true),
                    _ => {
                        let pick = (*sel).min(n - 1);
                        self.accept_suggestion(key, side, pick, cx);
                        return;
                    }
                }
            }
            FieldEvent::Submit { .. } => {
                let (_, suggestions) = view.fm.path_suggestions(side);
                let (sel, touched) = view.completion[i];
                if touched && sel < suggestions.len() {
                    self.accept_suggestion(key, side, sel, cx);
                    return;
                }
                let go = text.trim().to_owned();
                if !go.is_empty() {
                    view.fm.error = None;
                    view.fm.open_dir(side, files::expand_home(side, &go, view.fm.remote_home()));
                }
                window.focus(&self.focus);
            }
            FieldEvent::Cancel => {
                let path = view.fm.panel(side).path.clone();
                view.shown[i] = String::new();
                view.fm.panel(side).path_text = path;
                window.focus(&self.focus);
            }
        }
        cx.notify();
    }

    fn accept_suggestion(&mut self, key: u64, side: Side, pick: usize, cx: &mut Context<Self>) {
        let Some(view) = self.files_mut(key) else { return };
        let (head, suggestions) = view.fm.path_suggestions(side);
        let Some(name) = suggestions.get(pick) else { return };
        let text = format!("{head}{name}/");
        view.fm.panel(side).path_text = text.clone();
        view.completion[ix(side)] = (0, false);
        let end = text.len();
        view.paths[ix(side)].update(cx, |f, cx| {
            f.set_text(text, cx);
            f.select_range(end..end);
        });
        cx.notify();
    }

    // What the user does to the rows.

    fn row_down(&mut self, key: u64, side: Side, position: usize, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        let Some(view) = self.files_mut(key) else { return };
        let show_hidden = view.fm.show_hidden;
        view.fm.active = side;
        let panel = view.fm.panel(side);
        panel.ensure_order(show_hidden);
        let names = panel.ordered_names();
        let Some(name) = names.get(position).cloned() else { return };
        let cmd = if cfg!(target_os = "macos") { ev.modifiers.platform } else { ev.modifiers.control };
        let selected = panel.selected.contains(&name);
        if ev.button == MouseButton::Left && ev.click_count >= 2 {
            let is_dir = panel.entries.iter().any(|e| e.name == name && e.is_dir);
            let path = view.fm.path_of(side, &name);
            if is_dir {
                view.fm.open_dir(side, path);
            } else if view.fm.host.is_none() {
                view.fm.edit(side, &name);
            } else {
                view.fm.transfer(side, vec![name], None);
            }
        } else if ev.modifiers.shift {
            let anchor = panel.anchor.as_ref().and_then(|a| names.iter().position(|n| n == a)).unwrap_or(0);
            let (a, b) = (anchor.min(position), anchor.max(position));
            panel.selected = names[a..=b].iter().cloned().collect();
            panel.lead = Some(name);
        } else if cmd && ev.button == MouseButton::Left {
            if !panel.selected.remove(&name) {
                panel.selected.insert(name.clone());
            }
            panel.anchor = Some(name);
        } else if !selected {
            panel.selected = HashSet::from([name.clone()]);
            panel.anchor = Some(name);
        }
        cx.notify();
    }

    /// A click on a row already selected, among others: it alone stays selected (unless dragged).
    fn row_click(&mut self, key: u64, side: Side, position: usize, ev: &ClickEvent, cx: &mut Context<Self>) {
        let m = ev.modifiers();
        if m.shift || m.platform || m.control || ev.click_count() > 1 {
            return;
        }
        let Some(view) = self.files_mut(key) else { return };
        let panel = view.fm.panel(side);
        if let Some(name) = panel.ordered_names().get(position).cloned() {
            panel.selected = HashSet::from([name.clone()]);
            panel.anchor = Some(name);
            cx.notify();
        }
    }

    /// The selection rectangle reached row `position` (the number of rows: below them).
    fn marquee_to(&mut self, key: u64, side: Side, position: usize, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(view) = self.files_mut(key) else { return };
        let Some((s, origin)) = view.marquee.filter(|(s, _)| *s == side) else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            view.marquee = None;
            return;
        }
        let _ = s;
        let panel = view.fm.panel(side);
        let names = panel.ordered_names();
        let (a, b) = (origin.min(position), origin.max(position).min(names.len().saturating_sub(1)));
        let picked: HashSet<String> = if a < names.len() { names[a..=b].iter().cloned().collect() } else { HashSet::new() };
        if picked != panel.selected {
            panel.selected = picked;
            cx.notify();
        }
    }

    fn row_menu(&mut self, key: u64, side: Side, position: usize, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.row_down(key, side, position, ev, window, cx);
        let t = self.config.settings.language.strings();
        let Some(view) = self.files_mut(key) else { return };
        let connected = matches!(view.fm.status, Status::Ready);
        let local_only = view.fm.host.is_none();
        let can = side == Side::Local || connected;
        let panel = view.fm.panel(side);
        let selection = panel.selection();
        let Some(entry) = panel.ordered_names().get(position).and_then(|n| panel.entries.iter().find(|e| &e.name == n)).cloned() else { return };
        let dirs = panel.entries.iter().any(|e| e.is_dir && selection.contains(&e.name));
        let path = view.fm.path_of(side, &entry.name);
        let item = |label: &str, enabled: bool, act: FilesAct| Entry::Item { label: label.to_owned(), hint: String::new(), enabled, action: PaneAction::Files(act), checked: None, mono: false };
        let mut entries = Vec::new();
        if !local_only {
            entries.push(item(if side == Side::Local { t.files_upload } else { t.files_download }, connected, FilesAct::Transfer(side)));
        }
        let editable = !entry.is_dir && can;
        if editable && selection.len() == 1 {
            if files::viewable(&entry.name) {
                entries.push(item(t.image_preview, true, FilesAct::Edit(side, entry.name.clone())));
            } else {
                entries.push(item(t.files_edit, true, FilesAct::Edit(side, entry.name.clone())));
            }
            if entry.size > 1024 * 1024 {
                entries.push(item(t.viewer_open, true, FilesAct::View(side, entry.name.clone())));
            }
            if !files::viewable(&entry.name) {
                entries.push(item(t.files_watch, true, FilesAct::Watch(side, entry.name.clone())));
            }
            entries.push(item(t.open, true, FilesAct::Open(side, entry.name.clone(), OpenWith::Default)));
            let apps = if side == Side::Remote { crate::openwith::apps_for_name(&entry.name) } else { crate::openwith::apps_for(std::path::Path::new(&path)) };
            let mut with: Vec<Entry> = apps
                .into_iter()
                .map(|app| {
                    let label = if app.default { format!("{}  ({})", app.name, t.files_open_default) } else { app.name.clone() };
                    Entry::item_owned(label, PaneAction::Files(FilesAct::Open(side, entry.name.clone(), OpenWith::App(app))))
                })
                .collect();
            with.push(Entry::Separator);
            with.push(Entry::item_owned(t.files_open_other.to_owned(), PaneAction::Files(FilesAct::Open(side, entry.name.clone(), OpenWith::Choose))));
            entries.push(Entry::Sub { label: t.files_open_with.to_owned(), entries: with });
        }
        if entry.is_dir {
            entries.push(item(t.open, true, FilesAct::Go(side, path.clone())));
        }
        entries.push(Entry::Separator);
        if selection.len() == 1 {
            entries.push(item(t.rename, can, FilesAct::Rename(side, entry.name.clone())));
        }
        let key = |k: &str| if cfg!(target_os = "macos") { format!("⌘ {k}") } else { format!("Ctrl+{k}") };
        let keyed = |label: &str, hint: String, enabled: bool, act: FilesAct| Entry::Item { label: label.to_owned(), hint, enabled, action: PaneAction::Files(act), checked: None, mono: false };
        let pastable = view.fm.clip.is_some();
        entries.push(keyed(t.copy, key("C"), true, FilesAct::Clip(side, false)));
        entries.push(keyed(t.cut, key("X"), can, FilesAct::Clip(side, true)));
        entries.push(keyed(t.paste, key("V"), can && pastable, FilesAct::Paste(side)));
        entries.push(Entry::Separator);
        entries.push(item(t.files_move, can, FilesAct::MoveTo(side, false)));
        entries.push(item(t.files_copy_to, can, FilesAct::MoveTo(side, true)));
        entries.push(item(t.files_compress, can, FilesAct::Compress(side)));
        if selection.iter().all(|n| files::is_zip(n)) {
            entries.push(item(t.files_extract, can, FilesAct::Extract(side)));
        }
        entries.push(item(t.duplicate, can, FilesAct::Duplicate(side)));
        // Windows has no such permissions on this computer.
        if side == Side::Remote || cfg!(unix) {
            entries.push(item(t.files_permissions, can, FilesAct::Permissions(side)));
        }
        entries.push(item(t.files_new_file, can, FilesAct::NewFile(side)));
        entries.push(item(t.files_new_folder, can, FilesAct::NewFolder(side)));
        if dirs && can {
            entries.push(item(&format!("Σ  {}", t.files_dir_size), true, FilesAct::Sizes(side)));
        }
        entries.push(item(t.files_copy_path, true, FilesAct::CopyPath(path.clone())));
        if side == Side::Local {
            entries.push(item(t.open_location, true, FilesAct::Reveal(path)));
        }
        entries.push(Entry::Separator);
        entries.push(item(t.delete, true, FilesAct::Delete(side)));
        self.menu = Some(Menu::new(ev.position, entries));
        cx.notify();
    }

    /// The menu of the empty space under the rows.
    fn background_menu(&mut self, side: Side, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let pastable = self.shown_files().is_some_and(|v| v.fm.clip.is_some() && (side == Side::Local || matches!(v.fm.status, Status::Ready)));
        let item = |label: &str, act: FilesAct| Entry::Item { label: label.to_owned(), hint: String::new(), enabled: true, action: PaneAction::Files(act), checked: None, mono: false };
        let paste = Entry::Item { label: t.paste.to_owned(), hint: if cfg!(target_os = "macos") { "⌘ V".into() } else { "Ctrl+V".into() }, enabled: pastable, action: PaneAction::Files(FilesAct::Paste(side)), checked: None, mono: false };
        self.menu = Some(Menu::new(at, vec![paste, Entry::Separator, item(t.files_new_file, FilesAct::NewFile(side)), item(t.files_new_folder, FilesAct::NewFolder(side)), item(t.files_refresh, FilesAct::Refresh(side))]));
        cx.notify();
    }

    /// Does what a menu of the file manager in front asked.
    pub(super) fn files_action(&mut self, act: FilesAct, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(view) = self.tabs.get_mut(self.active).and_then(|t| t.files.as_mut()) else { return };
        let fm = &mut view.fm;
        fm.error = None;
        let selection = |fm: &mut FileManager, side: Side| fm.panel(side).selection();
        match act {
            FilesAct::Transfer(side) => {
                let names = selection(fm, side);
                fm.transfer(side, names, None);
            }
            FilesAct::Edit(side, name) => fm.edit(side, &name),
            FilesAct::View(side, name) => fm.view(side, &name),
            FilesAct::Watch(side, name) => fm.watch(side, &name),
            FilesAct::Open(side, name, how) => fm.open_with(side, &name, how),
            FilesAct::Go(side, path) => fm.open_dir(side, path),
            FilesAct::Rename(side, name) => fm.dialog = Some(Dialog::Rename { side, from: name.clone(), text: name }),
            FilesAct::MoveTo(side, copy) => {
                let dir = fm.panel(side).path.clone();
                let from = selection(fm, side).iter().map(|n| fm.path_of(side, n)).collect();
                fm.dialog = Some(Dialog::Move { side, from, text: dir.clone(), dir, copy });
            }
            FilesAct::Compress(side) => {
                let names = selection(fm, side);
                fm.compress(side, names, t);
            }
            FilesAct::Extract(side) => {
                let names = selection(fm, side);
                fm.extract(side, names, t);
            }
            FilesAct::Duplicate(side) => {
                let names = selection(fm, side);
                fm.duplicate(side, &names, t);
            }
            FilesAct::Clip(side, cut) => fm.take_clip(side, cut),
            FilesAct::Paste(side) => fm.paste(side, t),
            FilesAct::Permissions(side) => {
                let names = selection(fm, side);
                let panel = fm.panel(side);
                let chosen: Vec<&crate::sftp::Entry> = panel.entries.iter().filter(|e| names.contains(&e.name)).collect();
                let modes: Vec<Option<u32>> = chosen.iter().map(|e| e.mode).collect();
                let any_dir = chosen.iter().any(|e| e.is_dir);
                let owner = chosen.first().and_then(|e| e.owner.clone()).filter(|o| side == Side::Remote && chosen.iter().all(|e| e.owner.as_ref() == Some(o)));
                fm.dialog = Some(Dialog::Chmod { side, edit: Box::new(PermEdit::new(names, &modes, any_dir, owner)) });
            }
            FilesAct::NewFile(side) => fm.dialog = Some(Dialog::NewFile { side, text: String::new() }),
            FilesAct::NewFolder(side) => fm.dialog = Some(Dialog::Mkdir { side, text: String::new() }),
            FilesAct::Sizes(side) => {
                let names = selection(fm, side);
                let dirs: Vec<String> = fm.panel(side).entries.iter().filter(|e| e.is_dir && names.contains(&e.name)).map(|e| e.name.clone()).collect();
                fm.count_sizes(side, &dirs);
            }
            FilesAct::CopyPath(path) => cx.write_to_clipboard(gpui::ClipboardItem::new_string(path)),
            FilesAct::Reveal(path) => crate::config::reveal(std::path::Path::new(&path)),
            FilesAct::Delete(side) => {
                let names = selection(fm, side);
                if !names.is_empty() {
                    fm.dialog = Some(Dialog::Delete { side, names });
                }
            }
            FilesAct::Refresh(side) => fm.refresh(side),
            FilesAct::HitOpen(side, hit) => fm.open_hit(side, hit),
            FilesAct::HitReveal(side, hit) => fm.reveal_hit(side, &hit),
        }
        self.menu = None;
        window.focus(&self.focus);
        cx.notify();
    }

    /// Rows of the same side dropped on folder `dir` (a path), or rows of the other side dropped on this
    /// side (`dir`: the folder under the pointer, None: this side's folder).
    fn files_drop(&mut self, drag: &FilesDrag, side: Side, dir: Option<String>, cx: &mut Context<Self>) {
        let Some(view) = self.files_mut(drag.key) else { return };
        view.fm.error = None;
        if drag.side == side {
            if let Some(dir) = dir {
                let from: Vec<String> = drag.names.iter().map(|n| view.fm.path_of(side, n)).collect();
                // Not into one of the folders dragged.
                if !from.contains(&dir) {
                    view.fm.move_paths(side, from, &dir);
                }
            }
        } else {
            view.fm.transfer(drag.side, drag.names.clone(), dir);
        }
        cx.notify();
    }

    /// Files from the Finder dropped on side `side` (into `dir`, or its folder).
    fn files_import(&mut self, key: u64, side: Side, paths: &ExternalPaths, dir: Option<String>, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(view) = self.files_mut(key) else { return };
        if side == Side::Remote && !matches!(view.fm.status, Status::Ready) {
            return;
        }
        let paths: Vec<std::path::PathBuf> = paths.paths().iter().filter(|p| !p.as_os_str().is_empty()).cloned().collect();
        let dir = dir.unwrap_or_else(|| view.fm.panel(side).path.clone());
        view.fm.import(side, paths, dir, t);
        cx.notify();
    }

    /// Rows dragged out of the window, the button still down: handed over to the system.
    fn files_drag_out(&mut self, drag: &FilesDrag, position: gpui::Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let vp = window.viewport_size();
        let (x, y) = (f32::from(position.x), f32::from(position.y));
        let inside = x > 2. && y > 2. && x < f32::from(vp.width) - 2. && y < f32::from(vp.height) - 2.;
        if inside {
            return;
        }
        cx.stop_active_drag(window);
        if let Some(view) = self.files_mut(drag.key) {
            view.fm.drag_out(drag.side, drag.names.clone());
        }
        cx.notify();
    }

    /// The pointer while a divider of the file manager is dragged.
    pub(super) fn files_drag_cursor(&self) -> Option<gpui::CursorStyle> {
        let resize = self.tabs.get(self.active)?.files.as_ref()?.resize?;
        Some(match resize {
            FilesResize::Split => gpui::CursorStyle::ResizeColumn,
            FilesResize::Queue { .. } => gpui::CursorStyle::ResizeRow,
        })
    }

    pub(super) fn files_drag_end(&mut self) {
        if let Some(view) = self.tabs.get_mut(self.active).and_then(|t| t.files.as_mut()) {
            view.resize = None;
        }
    }

    /// The dividers of the file manager, dragged.
    pub(super) fn files_drag_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        let Some(view) = self.tabs.get_mut(self.active).and_then(|t| t.files.as_mut()) else { return false };
        let Some(resize) = view.resize else { return false };
        if ev.pressed_button != Some(MouseButton::Left) {
            view.resize = None;
            return false;
        }
        let b = view.body.get();
        match resize {
            FilesResize::Split => {
                let w = f32::from(b.size.width).max(1.);
                view.fm.split = ((f32::from(ev.position.x) - f32::from(b.origin.x)) / w).clamp(0.15, 0.85);
            }
            FilesResize::Queue { y, from } => {
                let max = (f32::from(b.size.height) + from - 120.).max(60.);
                view.fm.queue_h = Some((from - (f32::from(ev.position.y) - y)).clamp(60., max));
            }
        }
        cx.notify();
        true
    }

    /// The keys of the file manager in front, when no field has them: Delete / ⌘ ⌫, F2, Enter, ⌘ A,
    /// Space (an image's preview), ⌘ F (the search), the arrows, Home and End (Shift: the selection
    /// stretched), Page Up and Page Down.
    pub(super) fn files_key(&mut self, ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.preview_key(ev, window, cx) {
            return true;
        }
        if !self.focus.is_focused(window) || self.menu.is_some() {
            return false;
        }
        let t = self.config.settings.language.strings();
        let Some(view) = self.shown_files() else { return false };
        if view.preview.is_some() {
            return false;
        }
        if view.fm.dialog.is_some() {
            return false;
        }
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let cmd = if cfg!(target_os = "macos") { m.platform } else { m.control };
        let fm = &mut view.fm;
        let side = if fm.host.is_none() { Side::Local } else { fm.active };
        let selection = fm.panel(side).selection();
        let ready = side == Side::Local || matches!(fm.status, Status::Ready);
        match k.key.as_str() {
            "delete" if !m.modified() && !selection.is_empty() => fm.dialog = Some(Dialog::Delete { side, names: selection }),
            "backspace" if cmd && !selection.is_empty() => fm.dialog = Some(Dialog::Delete { side, names: selection }),
            "f2" if selection.len() == 1 => fm.dialog = Some(Dialog::Rename { side, from: selection[0].clone(), text: selection[0].clone() }),
            "enter" if !m.modified() && selection.len() == 1 => {
                let is_dir = fm.panel(side).entries.iter().any(|e| e.name == selection[0] && e.is_dir);
                if is_dir {
                    let path = fm.path_of(side, &selection[0]);
                    fm.open_dir(side, path);
                } else if ready {
                    fm.edit(side, &selection[0]);
                }
            }
            "space" if !m.modified() && selection.len() == 1 && files::viewable(&selection[0]) && ready => fm.preview(side, &selection[0]),
            "c" if cmd && !m.shift && !selection.is_empty() => fm.take_clip(side, false),
            "x" if cmd && !m.shift && !selection.is_empty() && ready => fm.take_clip(side, true),
            "v" if cmd && !m.shift && fm.clip.is_some() && ready => fm.paste(side, t),
            "a" if cmd => {
                let hidden = fm.show_hidden;
                let panel = fm.panel(side);
                panel.ensure_order(hidden);
                panel.selected = panel.ordered_names().into_iter().collect();
            }
            "f" if cmd => {
                fm.open_search();
                self.ensure_search_fields(window, cx);
            }
            "up" | "down" | "home" | "end" | "pageup" | "pagedown" if !cmd && !m.alt => {
                let by: isize = match k.key.as_str() {
                    "up" => -1,
                    "down" => 1,
                    "pageup" => -20,
                    "pagedown" => 20,
                    "home" => isize::MIN,
                    _ => isize::MAX,
                };
                let hidden = fm.show_hidden;
                if let Some(row) = fm.panel(side).step(by, m.shift, hidden) {
                    let strategy = if by < 0 { gpui::ScrollStrategy::Top } else { gpui::ScrollStrategy::Bottom };
                    view.lists[ix(side)].scroll_to_item(row, strategy);
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// Makes the fields of the searches just opened (and drops those closed).
    fn ensure_search_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let index = self.active;
        let Some(view) = self.tabs.get_mut(index).and_then(|t| t.files.as_mut()) else { return };
        let key = view.key;
        for side in SIDES {
            let open = view.fm.panel(side).search.is_some();
            match (&view.searches[ix(side)], open) {
                (None, true) => {
                    let field = cx.new(|cx| Field::new(t.files_search_name_hint, cx));
                    let sub = cx.subscribe_in(&field, window, move |this, field, ev: &FieldEvent, window, cx| this.files_search_event(key, side, field, ev, window, cx));
                    window.focus(&field.read(cx).focus.clone());
                    view.searches[ix(side)] = Some(field);
                    view._subs.push(sub);
                }
                (Some(_), false) => view.searches[ix(side)] = None,
                _ => {}
            }
        }
    }

    fn files_search_event(&mut self, key: u64, side: Side, field: &Entity<Field>, ev: &FieldEvent, window: &mut Window, cx: &mut Context<Self>) {
        let text = field.read(cx).text().to_owned();
        let Some(view) = self.files_mut(key) else { return };
        let Some(search) = view.fm.panel(side).search.as_mut() else { return };
        let count = search.hits.len();
        match ev {
            FieldEvent::Changed => {
                search.query = text;
                search.touch();
            }
            FieldEvent::Down if count > 0 => {
                let s = search.selected.map_or(0, |s| (s + 1).min(count - 1));
                search.selected = Some(s);
                view.hits[ix(side)].scroll_to_item(s, gpui::ScrollStrategy::Center);
            }
            FieldEvent::Up if count > 0 => {
                let s = search.selected.map_or(0, |s| s.saturating_sub(1));
                search.selected = Some(s);
                view.hits[ix(side)].scroll_to_item(s, gpui::ScrollStrategy::Center);
            }
            FieldEvent::Submit { .. } => match search.selected.and_then(|i| search.hits.get(i)).cloned() {
                Some(hit) if !search.waiting() => {
                    view.fm.open_hit(side, hit);
                    self.ensure_search_fields(window, cx);
                }
                _ => search.now(),
            },
            FieldEvent::Cancel => {
                view.fm.close_search(side);
                self.ensure_search_fields(window, cx);
                window.focus(&self.focus);
            }
            _ => {}
        }
        cx.notify();
    }

    fn toggle_search(&mut self, key: u64, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.files_mut(key) else { return };
        if view.fm.panel(side).search.is_some() {
            view.fm.close_search(side);
            window.focus(&self.focus);
        } else {
            view.fm.open_search_on(side);
        }
        self.ensure_search_fields(window, cx);
        cx.notify();
    }

    // The dialogs.

    fn files_answer(&mut self, outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(view) = self.dialog_view() else { return };
        // What was typed goes into the dialog first.
        if let Some(field) = &view.dialog_field {
            let typed = field.read(cx).text().to_owned();
            match view.fm.dialog.as_mut() {
                Some(Dialog::Rename { text, .. } | Dialog::Mkdir { text, .. } | Dialog::NewFile { text, .. }) => *text = typed,
                Some(Dialog::Chmod { edit, .. }) if edit.text != typed => {
                    edit.text = typed;
                    edit.text_changed();
                }
                _ => {}
            }
        }
        if outcome == Outcome::Confirm
            && let Some(Dialog::Move { side, dir, text, .. }) = view.fm.dialog.as_mut()
            && let Some(field) = &view.dialog_field
        {
            // A folder typed and not yet gone to: there.
            let typed = field.read(cx).text().trim().to_owned();
            if typed != *dir && !typed.is_empty() {
                let path = files::expand_home(*side, &typed, view.fm.home.as_deref());
                if *side == Side::Remote || std::path::Path::new(&path).is_dir() {
                    *text = path.clone();
                    *dir = path;
                }
            }
        }
        view.fm.answer(outcome, t);
        if view.fm.dialog.is_none() {
            view.dialog_field = None;
            view.dialog_for = None;
        }
        window.focus(&self.focus);
        cx.notify();
    }

    /// The field of the dialog open, made when it opens.
    pub(super) fn dialog_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.dialog_view() else { return };
        let renamed_dir = match &view.fm.dialog {
            Some(Dialog::Rename { from, side, .. }) => {
                let (from, side) = (from.clone(), *side);
                view.fm.panel(side).entries.iter().any(|e| e.name == from && e.is_dir)
            }
            _ => false,
        };
        let (what, text, select) = match &view.fm.dialog {
            Some(Dialog::Rename { from, text, .. }) => {
                let is_dir = renamed_dir;
                // The name picked, not its extension (typing replaces the name only).
                let stem = match text.rsplit_once('.') {
                    Some((stem, _)) if !stem.is_empty() && !is_dir => stem.len(),
                    _ => text.len(),
                };
                (format!("rename:{from}"), text.clone(), Some(0..stem))
            }
            Some(Dialog::Mkdir { .. }) => ("mkdir".to_owned(), String::new(), None),
            Some(Dialog::NewFile { .. }) => ("newfile".to_owned(), String::new(), None),
            Some(Dialog::Move { from, dir, .. }) => (format!("move:{}", from.join("\n")), dir.clone(), None),
            Some(Dialog::Chmod { edit, .. }) => (format!("chmod:{}", edit.names.join("\n")), edit.text.clone(), None),
            _ => {
                view.dialog_field = None;
                view.dialog_for = None;
                return;
            }
        };
        if view.dialog_for.as_deref() == Some(what.as_str()) {
            return;
        }
        let field = cx.new(|cx| {
            let mut f = Field::new("", cx);
            f.set_text(text, cx);
            if let Some(range) = select {
                f.select_range(range);
            }
            f
        });
        let sub = cx.subscribe_in(&field, window, |this, field, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Submit { .. } => {
                let go_in_move = this.tabs.get(this.active).and_then(|t| t.files.as_ref()).is_some_and(|v| matches!(v.fm.dialog, Some(Dialog::Move { .. })));
                if go_in_move {
                    this.move_dialog_go(field.read(cx).text().trim().to_owned(), cx);
                } else {
                    this.files_answer(Outcome::Confirm, window, cx);
                }
            }
            FieldEvent::Cancel => this.files_answer(Outcome::Cancel, window, cx),
            FieldEvent::Changed => {
                let typed = field.read(cx).text().to_owned();
                if let Some(Dialog::Chmod { edit, .. }) = this.tabs.get_mut(this.active).and_then(|t| t.files.as_mut()).and_then(|v| v.fm.dialog.as_mut()) {
                    edit.text = typed;
                    edit.text_changed();
                    cx.notify();
                }
            }
            _ => {}
        });
        window.focus(&field.read(cx).focus.clone());
        view.dialog_field = Some(field);
        view.dialog_for = Some(what);
        view._subs.push(sub);
    }

    /// The move dialog browses to `path` (typed, or a folder clicked).
    fn move_dialog_go(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(view) = self.dialog_view() else { return };
        let home = view.fm.home.clone();
        if let Some(Dialog::Move { side, dir, text, .. }) = view.fm.dialog.as_mut() {
            let path = files::expand_home(*side, &path, home.as_deref());
            if !path.is_empty() && (*side == Side::Remote || std::path::Path::new(&path).is_dir()) {
                *text = path.clone();
                *dir = path.clone();
                if let Some(field) = &view.dialog_field {
                    field.update(cx, |f, cx| f.set_text(path, cx));
                }
            }
        }
        cx.notify();
    }

    fn chmod_toggle(&mut self, bit: usize, cx: &mut Context<Self>) {
        let Some(view) = self.dialog_view() else { return };
        if let Some(Dialog::Chmod { edit, .. }) = view.fm.dialog.as_mut() {
            edit.bits[bit] = if edit.bits[bit] == Tri::On { Tri::Off } else { Tri::On };
            edit.text = edit.octal();
            edit.invalid = false;
            let text = edit.text.clone();
            if let Some(field) = &view.dialog_field {
                field.update(cx, |f, cx| f.set_text(text, cx));
            }
        }
        cx.notify();
    }

    // The drawing.

    /// The file manager of the tab in front, in place of its terminal.
    pub(super) fn files_view(&mut self, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let index = self.active;
        let tab = self.tabs.get(index)?;
        if !tab.show_files || tab.doc.is_some() || tab.show_diff {
            return None;
        }
        self.ensure_search_fields(window, cx);
        self.dialog_field(window, cx);
        let t = self.config.settings.language.strings();
        let host_name = self.tabs[index].title(cx);
        let view = self.tabs[index].files.as_mut()?;
        let key = view.key;
        let fm = &mut view.fm;
        let local_only = fm.host.is_none();

        // The bar: the host, its state, hidden files, refresh, the terminal.
        let (state, color) = match &fm.status {
            _ if local_only => (String::new(), g.muted),
            Status::Connecting => (t.files_connecting.to_owned(), g.muted),
            Status::Ready => (t.files_connected.to_owned(), colors::success()),
            Status::Closed(_) => (t.files_disconnected.to_owned(), colors::danger()),
        };
        let closed = match &fm.status {
            Status::Closed(reason) if !local_only => Some(reason.clone()),
            _ => None,
        };
        let hidden = fm.show_hidden;
        let bar = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(16.))
            .h(px(44.))
            .flex_none()
            .border_b_1()
            .border_color(g.edge)
            .child(icon("folder", 16., g.accent))
            .child(div().font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().child(host_name))
            .child(div().text_size(px(12.5)).text_color(color).child(state))
            .when_some(closed, |d, reason| {
                d.when(!reason.is_empty(), |d| d.child(div().id("fm-why").text_color(colors::danger()).child("ⓘ").tooltip(super::tree::tooltip(reason))))
                    .child(chip(g, "fm-reconnect", &format!("↻  {}", t.reconnect)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.files_reconnect(index, cx))))
            })
            .child(div().flex_1())
            .child(
                div()
                    .id("fm-hidden")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(view) = this.files_mut(key) {
                            view.fm.show_hidden = !view.fm.show_hidden;
                        }
                        cx.notify();
                    }))
                    .child(checkbox(g, hidden))
                    .child(t.files_hidden),
            )
            .child(icon_button(g, "fm-refresh", "refresh", t.files_refresh).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(view) = this.files_mut(key) {
                    view.fm.refresh(Side::Local);
                    view.fm.refresh(Side::Remote);
                }
                cx.notify();
            })))
            .child(chip(g, "fm-terminal", &format!("⌨  {}", t.files_terminal)).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.toggle_files(index, false, window, cx))));

        let (split, queue_h) = (fm.split, fm.queue_h.unwrap_or(150.));
        // A big file's viewer or the images' preview, in the place of the sides and the queue.
        if let Some(preview) = self.preview_view(index, g, t, window, cx) {
            let content = glass_panel(g).id("files-view").size_full().rounded(px(20.)).flex().flex_col().overflow_hidden().child(bar).child(preview);
            let dialog = self.files_dialog(false, g, t, cx);
            return Some(div().size_full().relative().child(content).children(dialog).into_any_element());
        }
        // The two sides, the divider between them, the queue below.
        let left = self.side_view(index, Side::Local, g, t, cx);
        let right = (!local_only).then(|| self.side_view(index, Side::Remote, g, t, cx));
        let view = self.tabs[index].files.as_mut()?;
        let body_cell = view.body.clone();
        let divider = div()
            .id("fm-split")
            .w(px(8.))
            .h_full()
            .flex_none()
            .cursor_col_resize()
            .flex()
            .justify_center()
            .child(div().w(px(1.)).h_full().bg(g.edge))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    if let Some(view) = this.files_mut(key) {
                        view.resize = Some(FilesResize::Split);
                    }
                    cx.stop_propagation();
                }),
            );
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .relative()
            .p(px(8.))
            .child(canvas(move |b, _, _| body_cell.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(div().h_full().min_w_0().when(right.is_some(), |d| d.w(relative(split))).when(right.is_none(), |d| d.flex_1()).child(left))
            .when_some(right, |d, right| d.child(divider).child(div().h_full().flex_1().min_w_0().child(right)));
        let queue = self.queue_view(index, queue_h, g, t, cx);
        let content = glass_panel(g)
            .id("files-view")
            .size_full()
            .rounded(px(20.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_drag_move::<FilesDrag>(cx.listener(|this, ev: &gpui::DragMoveEvent<FilesDrag>, window, cx| {
                let drag = ev.drag(cx).clone();
                this.files_drag_out(&drag, ev.event.position, window, cx);
            }))
            .child(bar)
            .child(body)
            .child(queue);
        let dialog = self.files_dialog(false, g, t, cx);
        Some(div().size_full().relative().child(content).children(dialog).into_any_element())
    }

    /// One side: its title and buttons, the path, the columns, the rows (or the search in their place).
    fn side_view(&mut self, index: usize, side: Side, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> AnyElement {
        let view = self.tabs[index].files.as_mut().expect("files");
        let key = view.key;
        let (head, suggestions) = view.fm.path_suggestions(side);
        let completion = view.completion[ix(side)];
        let path_field = view.paths[ix(side)].clone();
        let search_field = view.searches[ix(side)].clone();
        let list_scroll = view.lists[ix(side)].clone();
        let hits_scroll = view.hits[ix(side)].clone();
        let fm = &mut view.fm;
        let connected = matches!(fm.status, Status::Ready);
        let connecting = fm.connecting();
        let host_label = fm.host_label.clone();
        let show_hidden = fm.show_hidden;
        let active = fm.active == side;
        let can = side == Side::Local || connected;
        let path = fm.panel(side).path.clone();
        let parent = FileManager::parent_of(side, &path);
        let has_parent = parent != path && can;
        let selection_empty = fm.panel(side).selected.is_empty();
        let searching = fm.panel(side).search.is_some();
        let sort = fm.panel(side).sort;
        let title = if side == Side::Local { t.files_local } else { t.files_remote };
        let suggesting = !suggestions.is_empty();

        let buttons = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(icon_button(g, ("fm-up", ix(side)), "arrow-up", t.files_parent).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(view) = this.files_mut(key) {
                    let path = view.fm.panel(side).path.clone();
                    view.fm.open_dir(side, FileManager::parent_of(side, &path));
                }
                cx.notify();
            })))
            .child(icon_button(g, ("fm-home", ix(side)), "home", t.files_home).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(view) = this.files_mut(key) {
                    view.fm.go_home(side);
                }
                cx.notify();
            })))
            .child(icon_button(g, ("fm-zip", ix(side)), "archive", t.files_compress_hint).when(can && !selection_empty, |d| d.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.files_action(FilesAct::Compress(side), window, cx)))).when(!can || selection_empty, |d| d.opacity(0.4)))
            .child(icon_button(g, ("fm-search", ix(side)), "search", t.files_search_hint).when(searching, |d| d.bg(g.picked)).when(can, |d| d.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.toggle_search(key, side, window, cx)))).when(!can, |d| d.opacity(0.4)))
            .child(icon_button(g, ("fm-new", ix(side)), "plus", t.files_new).when(can, |d| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        let t = this.config.settings.language.strings();
                        let item = |label: &str, act: FilesAct| Entry::Item { label: label.to_owned(), hint: String::new(), enabled: true, action: PaneAction::Files(act), checked: None, mono: false };
                        this.menu = Some(Menu::new(ev.position, vec![item(t.files_new_file, FilesAct::NewFile(side)), item(t.files_new_folder, FilesAct::NewFolder(side))]));
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
            }).when(!can, |d| d.opacity(0.4)));

        // The path, with the folders completing what is typed under it.
        let path_box = div()
            .relative()
            .flex_1()
            .min_w_0()
            .when(!suggesting, |d| d.overflow_hidden())
            .px(px(8.))
            .py(px(4.))
            .rounded(px(8.))
            .bg(g.hover)
            .border_1()
            .border_color(if active { with_alpha_hsla(g.accent, 0.5) } else { g.edge })
            .font_family(crate::ui::pane::mono_font())
            .text_size(px(12.5))
            .child(path_field)
            .when(suggesting, |d| {
                let rows = suggestions.iter().enumerate().map(|(i, name)| {
                    div()
                        .id(("fm-sugg", i))
                        .px(px(8.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .when(i == completion.0 && completion.1, |d| d.bg(g.picked))
                        .hover(|s| s.bg(g.hover))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.accept_suggestion(key, side, i, cx)))
                        .child(format!("{}/", files::display_name(name)))
                });
                d.child(
                    glass_panel(g)
                        .absolute()
                        .top(px(30.))
                        .left_0()
                        .min_w(px(200.))
                        .max_w(px(380.))
                        .p(px(4.))
                        .rounded(px(10.))
                        .bg(with_alpha_hsla(g.panel, 0.98))
                        .flex()
                        .flex_col()
                        .children(rows)
                        .child(div().px(px(8.)).pt(px(4.)).text_size(px(11.)).font_family(crate::ui::ui_font()).text_color(g.muted).child(t.files_complete_hint)),
                )
            });
        let _ = head;
        let header = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .flex_none()
            .child(div().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(g.muted).child(title.to_uppercase()))
            .child(div().flex().items_center().gap(px(6.)).child(buttons).child(path_box));

        let frame = div()
            .id(("fm-side", ix(side)))
            .size_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(8.))
            .rounded(px(14.))
            .border_1()
            .border_color(if active { with_alpha_hsla(g.accent, 0.45) } else { g.edge })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    if let Some(view) = this.files_mut(key) {
                        view.fm.active = side;
                    }
                    cx.notify();
                }),
            )
            .child(header);

        // The search, in place of the listing.
        if let (Some(search), Some(field)) = (view.fm.panel(side).search.as_deref(), search_field) {
            return frame.child(search_view(key, side, search, field, show_hidden, active, hits_scroll, g, t, cx)).into_any_element();
        }

        // The columns, sortable.
        let col = |by: SortBy, label: &str, width: Option<f32>| {
            let arrow = if sort.0 == by { if sort.1 { " ▲" } else { " ▼" } } else { "" };
            div()
                .id(SharedString::from(format!("fm-col-{}-{by:?}", ix(side))))
                .when_some(width, |d, w| d.w(px(w)).flex_none())
                .when(width.is_none(), |d| d.flex_1().min_w_0())
                .px(px(4.))
                .cursor_pointer()
                .text_size(px(11.5))
                .text_color(g.muted)
                .hover(|s| s.text_color(g.text))
                .when(by == SortBy::Size, |d| d.flex().justify_end())
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(view) = this.files_mut(key) {
                        let panel = view.fm.panel(side);
                        panel.sort = if panel.sort.0 == by { (by, !panel.sort.1) } else { (by, true) };
                    }
                    cx.notify();
                }))
                .child(format!("{label}{arrow}"))
        };
        let with_mode = side == Side::Remote;
        let columns = div()
            .flex()
            .items_center()
            .h(px(20.))
            .flex_none()
            .pl(px(26.))
            .child(col(SortBy::Name, t.files_name, None))
            .child(col(SortBy::Size, t.files_size, Some(80.)))
            .child(col(SortBy::Modified, t.files_modified, Some(125.)))
            .when(with_mode, |d| d.child(col(SortBy::Mode, t.files_mode, Some(90.))));

        // "..": the folder above (double click to go, drop to move there).
        let up = has_parent.then(|| {
            let (parent_go, parent_drop, parent_import) = (parent.clone(), parent.clone(), parent.clone());
            div()
                .id(("fm-dotdot", ix(side)))
                .h(px(ROW_H))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(6.))
                .rounded(px(6.))
                .hover(|s| s.bg(g.hover))
                .tooltip(super::tree::tooltip(parent.clone()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        if ev.click_count >= 2
                            && let Some(view) = this.files_mut(key)
                        {
                            view.fm.open_dir(side, parent_go.clone());
                            cx.notify();
                        }
                    }),
                )
                .drag_over::<FilesDrag>(move |s, _, _, cx| s.bg(with_alpha_hsla(cx.global::<Look>().glass.accent, 0.35)))
                .on_drop(cx.listener(move |this, d: &FilesDrag, _, cx| {
                    cx.stop_propagation();
                    this.files_drop(d, side, Some(parent_drop.clone()), cx);
                }))
                .drag_over::<ExternalPaths>(move |s, _, _, cx| s.bg(with_alpha_hsla(cx.global::<Look>().glass.accent, 0.35)))
                .on_drop(cx.listener(move |this, p: &ExternalPaths, _, cx| {
                    cx.stop_propagation();
                    this.files_import(key, side, p, Some(parent_import.clone()), cx);
                }))
                .child(icon("folder", 15., super::tree::glyph_color(g, true)))
                .child("..")
        });

        // The rows: only those on screen are laid out (folders can hold tens of thousands).
        let fm = &mut view.fm;
        let panel_path = fm.panel(side).path.clone();
        let sizes: std::collections::HashMap<String, Option<Result<u64, String>>> = fm
            .dir_sizes
            .iter()
            .filter(|((s, p), _)| *s == side && FileManager::parent_of(side, p) == panel_path)
            .map(|((_, p), size)| (FileManager::name_of(side, p), size.clone()))
            .collect();
        let panel = fm.panel(side);
        panel.ensure_order(show_hidden);
        let loading = panel.loading;
        let rows: Rc<Vec<(crate::sftp::Entry, bool)>> = Rc::new(panel.order.iter().map(|&i| (panel.entries[i].clone(), panel.selected.contains(&panel.entries[i].name))).collect());
        let count = if can { rows.len() } else { 0 };
        let note = if side == Side::Remote && !connected && connecting {
            Some(format!("{}{}", t.files_connecting_server, host_label.map(|h| format!("\n{h}")).unwrap_or_default()))
        } else if side == Side::Remote && !connected {
            Some(t.files_not_connected.to_owned())
        } else if count == 0 {
            Some(if loading { t.files_loading } else { t.files_empty }.to_owned())
        } else {
            None
        };
        let path_for_rows = panel_path.clone();
        let list = uniform_list(
            SharedString::from(format!("fm-rows-{key}-{}", ix(side))),
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                let g = cx.global::<Look>().glass.clone();
                let t = this.config.settings.language.strings();
                range
                    .filter_map(|position| {
                        let (entry, selected) = rows.get(position)?.clone();
                        let path = if side == Side::Local { std::path::Path::new(&path_for_rows).join(&entry.name).display().to_string() } else { crate::sftp::join(&path_for_rows, &entry.name) };
                        Some(file_row(key, side, position, &entry, selected, active, path, sizes.get(&entry.name).cloned(), with_mode, &g, t, cx).into_any_element())
                    })
                    .collect()
            }),
        )
        .track_scroll(list_scroll)
        .flex_1();
        let rows_len = count;
        let background = div()
            .id(("fm-bg", ix(side)))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    // Under the rows: the selection cleared, a rectangle may start.
                    window.focus(&this.focus);
                    if let Some(view) = this.files_mut(key) {
                        view.fm.active = side;
                        view.fm.panel(side).selected.clear();
                        view.marquee = Some((side, rows_len));
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| this.marquee_to(key, side, rows_len, ev, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _, _, _| {
                    if let Some(view) = this.files_mut(key) {
                        view.marquee = None;
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    if let Some(view) = this.files_mut(key) {
                        view.fm.panel(side).selected.clear();
                    }
                    this.background_menu(side, ev.position, cx);
                }),
            )
            .drag_over::<FilesDrag>(move |s, d, _, cx| if d.side != side { s.border_2().border_color(cx.global::<Look>().glass.accent).rounded(px(8.)) } else { s })
            .on_drop(cx.listener(move |this, d: &FilesDrag, _, cx| this.files_drop(d, side, None, cx)))
            .drag_over::<ExternalPaths>(move |s, _, _, cx| s.border_2().border_color(cx.global::<Look>().glass.accent).rounded(px(8.)))
            .on_drop(cx.listener(move |this, p: &ExternalPaths, _, cx| this.files_import(key, side, p, None, cx)))
            .when_some(note, |d, note| d.child(div().p(px(8.)).text_size(px(12.5)).text_color(g.muted).children(note.lines().map(|l| div().child(l.to_owned())).collect::<Vec<_>>())))
            .child(list);
        frame.child(columns).children(up).child(background).into_any_element()
    }

    /// The queue: what goes on and what went, with the last error.
    fn queue_view(&mut self, index: usize, height: f32, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> AnyElement {
        let view = self.tabs[index].files.as_mut().expect("files");
        let key = view.key;
        let scroll = view.queue.clone();
        let fm = &view.fm;
        let error = fm.error.clone();
        let lines_of: Vec<QueueLine> = fm.transfers.iter().map(|tr| QueueLine::of(tr, fm.jobs.iter().any(|(id, ..)| *id == tr.id), t)).collect();
        let finished = fm.transfers.iter().any(|t| matches!(t.state, TransferState::Done(_) | TransferState::Failed(_)));
        let lines: Rc<Vec<QueueLine>> = Rc::new(lines_of);
        let n = lines.len();
        if n > view.queue_len {
            scroll.scroll_to_item(n - 1, gpui::ScrollStrategy::Bottom);
        }
        view.queue_len = n;
        let list = uniform_list(
            SharedString::from(format!("fm-queue-{key}")),
            n,
            cx.processor(move |_this, range: std::ops::Range<usize>, _window, cx| {
                let g = cx.global::<Look>().glass.clone();
                range.filter_map(|i| lines.get(i).map(|l| queue_row(key, l, &g, cx).into_any_element())).collect()
            }),
        )
        .track_scroll(scroll)
        .flex_1();
        let edge = div()
            .id("fm-queue-edge")
            .h(px(6.))
            .w_full()
            .flex_none()
            .cursor_row_resize()
            .border_t_1()
            .border_color(g.edge)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    if let Some(view) = this.files_mut(key) {
                        view.resize = Some(FilesResize::Queue { y: f32::from(ev.position.y), from: height });
                    }
                    cx.stop_propagation();
                }),
            );
        div()
            .h(px(height))
            .flex_none()
            .flex()
            .flex_col()
            .child(edge)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(16.))
                    .h(px(26.))
                    .flex_none()
                    .child(div().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(g.muted).child(t.files_transfers.to_uppercase()))
                    .when_some(error, |d, e| d.child(div().id("fm-error").flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().text_size(px(12.)).text_color(colors::danger()).tooltip(super::tree::tooltip(e.clone())).child(format!("⚠ {e}"))))
                    .child(div().flex_1())
                    .child(chip(g, "fm-clear", t.files_clear).when(!finished && self.tabs[index].files.as_ref().is_some_and(|v| v.fm.error.is_none()), |d| d.opacity(0.4)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(view) = this.files_mut(key) {
                            view.fm.transfers.retain(|t| matches!(t.state, TransferState::Queued | TransferState::Running));
                            view.fm.error = None;
                        }
                        cx.notify();
                    }))),
            )
            .when(n == 0, |d| d.child(div().px(px(16.)).text_size(px(12.)).text_color(g.muted).child(t.files_no_transfer)))
            .child(div().flex_1().min_h_0().px(px(10.)).pb(px(6.)).flex().flex_col().child(list))
            .into_any_element()
    }

    /// The dialog open, over the file manager.
    pub(super) fn files_dialog(&mut self, tree: bool, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = if tree { self.tree.ops.as_deref_mut()? } else { self.tabs.get_mut(self.active)?.files.as_mut()? };
        let field = view.dialog_field.clone();
        let remember = view.fm.remember_choice;
        let move_folders = match &view.fm.dialog {
            Some(Dialog::Move { side, dir, .. }) => {
                let (side, dir) = (*side, dir.clone());
                Some(view.fm.subfolders(side, &dir))
            }
            _ => None,
        };
        let dialog = view.fm.dialog.as_ref()?;
        let title_of = |text: String| div().text_size(px(17.)).font_weight(FontWeight::BOLD).child(text);
        let list = |names: &[String]| {
            let mut shown: Vec<String> = names.iter().take(8).map(|n| format!("•  {n}")).collect();
            if names.len() > 8 {
                shown.push(format!("…  +{}", names.len() - 8));
            }
            div().p(px(10.)).rounded(px(12.)).bg(g.hover).flex().flex_col().font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).children(shown.into_iter().map(|l| div().whitespace_nowrap().overflow_hidden().text_ellipsis().child(l)))
        };
        let field_box = |field: Option<Entity<Field>>| field.map(|f| div().px(px(10.)).py(px(7.)).rounded(px(10.)).bg(g.hover).border_1().border_color(g.accent).child(f));
        let remember_box = div()
            .id("fm-remember")
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .text_size(px(13.))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(view) = this.dialog_view() {
                    view.fm.remember_choice = !view.fm.remember_choice;
                }
                cx.notify();
            }))
            .child(checkbox(g, remember))
            .child(t.files_remember_choice);
        let mut body = div().flex().flex_col().gap(px(10.));
        // The buttons: (label, outcome, main, danger, enabled).
        let mut buttons: Vec<(&'static str, Outcome, bool, bool, bool)> = Vec::new();
        match dialog {
            Dialog::Rename { .. } | Dialog::Mkdir { .. } | Dialog::NewFile { .. } => {
                let heading = match dialog {
                    Dialog::Rename { .. } => t.rename,
                    Dialog::Mkdir { .. } => t.files_new_folder,
                    _ => t.files_new_file,
                };
                body = body.child(title_of(heading.to_owned())).children(field_box(field));
                buttons.push((t.confirm, Outcome::Confirm, true, false, true));
            }
            Dialog::Move { side, from, dir, copy, .. } => {
                let side = *side;
                let names: Vec<String> = from.iter().map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p).to_owned()).collect();
                let rows: Vec<AnyElement> = match move_folders.flatten() {
                    None => vec![div().p(px(8.)).text_color(g.muted).child("…").into_any_element()],
                    Some(folders) if folders.is_empty() => vec![div().p(px(8.)).text_size(px(12.5)).text_color(g.muted).child(t.files_move_empty).into_any_element()],
                    Some(folders) => folders
                        .into_iter()
                        .enumerate()
                        .map(|(i, name)| {
                            let path = if side == Side::Local { std::path::Path::new(dir.as_str()).join(&name).display().to_string() } else { crate::sftp::join(dir, &name) };
                            // Not into one of the items moved.
                            let moved = from.contains(&path);
                            div()
                                .id(("fm-move-dir", i))
                                .h(px(26.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .rounded(px(6.))
                                .text_size(px(13.))
                                .when(moved, |d| d.opacity(0.4))
                                .when(!moved, |d| d.cursor_pointer().hover(|s| s.bg(g.hover)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.move_dialog_go(path.clone(), cx))))
                                .child(icon("folder", 14., super::tree::glyph_color(g, true)))
                                .child(files::display_name(&name))
                                .into_any_element()
                        })
                        .collect(),
                };
                let parent = FileManager::parent_of(side, dir);
                let sep = if side == Side::Local { std::path::MAIN_SEPARATOR } else { '/' };
                let inside = |p: &String| dir == p || dir.starts_with(&format!("{}{sep}", p.trim_end_matches(sep)));
                let here = from.iter().all(|p| FileManager::parent_of(side, p) == *dir);
                let enabled = !here && !from.iter().any(inside);
                body = body
                    .child(title_of(if *copy { t.files_copy_title } else { t.files_move_title }.replace("{n}", &from.len().to_string())))
                    .child(list(&names))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(icon_button(g, "fm-move-up", "arrow-up", t.files_parent).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.move_dialog_go(parent.clone(), cx))))
                            .child(div().flex_1().children(field_box(field)).font_family(crate::ui::pane::mono_font()).text_size(px(12.5))),
                    )
                    .child(div().id("fm-move-list").h(px(240.)).overflow_y_scroll().p(px(4.)).rounded(px(10.)).border_1().border_color(g.edge).children(rows));
                buttons.push((if *copy { t.files_copy_here } else { t.files_move_here }, Outcome::Confirm, true, false, enabled));
            }
            Dialog::Delete { names, .. } => {
                body = body.child(title_of(t.files_delete_title.replace("{n}", &names.len().to_string()))).child(list(names)).child(div().text_size(px(12.5)).text_color(g.muted).child(t.files_delete_body));
                buttons.push((t.delete, Outcome::Confirm, true, true, true));
            }
            Dialog::PromiseConflict(ask) => {
                body = body.child(title_of(t.files_conflict_title.replace("{n}", "1"))).child(list(&[ask.name().to_owned()])).child(div().text_size(px(12.)).text_color(g.muted).child(ask.dir.display().to_string()));
                buttons.push((t.files_keep_both, Outcome::Skip, false, false, true));
                buttons.push((t.files_overwrite, Outcome::Confirm, true, false, true));
            }
            Dialog::Chmod { edit, .. } => {
                body = body.child(title_of(t.files_permissions.trim_end_matches('…').to_owned())).child(chmod_view(edit, field_box(field), g, t, cx));
                buttons.push((t.confirm, Outcome::Confirm, true, false, !edit.invalid));
            }
            Dialog::Conflict { existing, .. } | Dialog::MoveConflict { existing, .. } | Dialog::CopyConflict { existing, .. } | Dialog::ImportConflict { existing, .. } => {
                body = body.child(title_of(t.files_conflict_title.replace("{n}", &existing.len().to_string()))).child(list(existing));
                if matches!(dialog, Dialog::CopyConflict { .. }) {
                    body = body.child(div().text_size(px(12.)).text_color(g.muted).child(t.files_copy_merge_hint));
                }
                if matches!(dialog, Dialog::MoveConflict { .. }) {
                    body = body.child(div().text_size(px(12.)).text_color(g.muted).child(t.files_merge_hint));
                }
                body = body.child(remember_box);
                if matches!(dialog, Dialog::CopyConflict { .. }) {
                    buttons.push((t.files_keep_both, Outcome::KeepBoth, false, false, true));
                }
                buttons.push((t.files_skip, Outcome::Skip, false, false, true));
                buttons.push((t.files_overwrite, Outcome::Confirm, true, false, true));
            }
        }
        let buttons = std::iter::once((t.cancel, Outcome::Cancel, false, false, true)).chain(buttons).enumerate().map(|(i, (label, outcome, main, danger, enabled))| {
            let b = div().id(("fm-dlg-b", i)).px(px(18.)).py(px(8.)).rounded_full().font_weight(FontWeight::SEMIBOLD).child(label);
            let b = if danger {
                b.bg(colors::danger()).text_color(gpui::white())
            } else if main {
                b.bg(g.accent).text_color(g.on_accent)
            } else {
                b.bg(g.hover).border_1().border_color(g.edge).hover(|s| s.bg(g.picked))
            };
            if enabled { b.cursor_pointer().on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.files_answer(outcome, window, cx))) } else { b.opacity(0.4) }
        });
        Some(
            div()
                .id("fm-veil")
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .rounded(px(20.))
                .bg(gpui::hsla(0., 0., 0., 0.35))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.files_answer(Outcome::Cancel, window, cx)))
                .child(
                    glass_panel(g)
                        .id("fm-dialog")
                        .w(px(460.))
                        .p(px(22.))
                        .rounded(px(24.))
                        .bg(with_alpha_hsla(g.panel, 0.97))
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(body)
                        .child(div().flex().justify_end().gap(px(8.)).children(buttons)),
                )
                .into_any_element(),
        )
    }
}

/// A line of the queue, as shown.
struct QueueLine {
    id: u64,
    icon: &'static str,
    label: String,
    text: String,
    tip: String,
    fraction: f32,
    color: gpui::Hsla,
    stoppable: bool,
}

impl QueueLine {
    fn of(tr: &files::Transfer, local_job: bool, t: &Strings) -> Self {
        let fraction = if matches!(tr.state, TransferState::Done(_)) { 1.0 } else if tr.total > 0 { tr.done as f32 / tr.total as f32 } else { 0.0 };
        let secs = tr.started.elapsed().as_secs_f64().max(0.1);
        // The changes say what they do (the transfers show it by their arrow).
        let (doing, did) = match tr.kind {
            Kind::Zip => (t.files_compressing, t.files_compressed),
            Kind::Unzip => (t.files_extracting, t.files_extracted),
            Kind::Delete => (t.files_deleting, t.files_deleted),
            Kind::Move => (t.files_moving, t.files_moved),
            Kind::Copy => (t.files_copying, t.files_copied),
            Kind::Chmod => (t.files_chmoding, t.files_chmoded),
            Kind::Download | Kind::Upload => ("", ""),
        };
        // Nothing counted yet, or nothing to count.
        let unknown = tr.state == TransferState::Running && tr.total == 0 && !doing.is_empty();
        let text = match &tr.state {
            TransferState::Queued => t.files_queued.to_owned(),
            TransferState::Running if unknown => doing.to_owned(),
            TransferState::Running if tr.kind.items() => format!("{doing}  {}", t.files_items_progress.replace("{done}", &tr.done.to_string()).replace("{n}", &tr.total.to_string())),
            TransferState::Running => {
                // The recent speed once known (the average before), and the time left at it.
                let speed = if tr.rate > 0.0 { tr.rate } else { tr.done as f64 / secs };
                let left = (speed > 0.0 && tr.total > tr.done && secs > 1.0).then(|| (tr.total - tr.done) as f64 / speed);
                let eta = left.map(|l| format!("  ·  {}", t.files_eta.replace("{t}", &files::duration_text(l)))).unwrap_or_default();
                let doing = if doing.is_empty() { String::new() } else { format!("{doing}  ") };
                format!("{doing}{} / {}  ·  {}/s{eta}", files::format_size(tr.done, t), files::format_size(tr.total, t), files::format_size(speed as u64, t))
            }
            TransferState::Done(skipped) => {
                let took = tr.took.map(|d| format!("  ·  {}", t.files_took.replace("{t}", &files::duration_text(d.as_secs_f64())))).unwrap_or_default();
                let skipped = if *skipped == 0 { String::new() } else { format!("  ·  {}", t.files_skipped.replace("{n}", &skipped.to_string())) };
                let amount = match tr.kind {
                    Kind::Download | Kind::Upload | Kind::Copy => Some(files::format_size(tr.total, t)),
                    _ if tr.kind.items() && tr.total > 0 => Some(t.files_n_items.replace("{n}", &tr.total.to_string())),
                    _ => None,
                };
                let parts: Vec<String> = [(!did.is_empty()).then(|| did.to_owned()), amount].into_iter().flatten().collect();
                format!("✔  {}{took}{skipped}", parts.join("  ·  "))
            }
            TransferState::Failed(e) if e == "cancelled" => t.files_cancelled.to_owned(),
            TransferState::Failed(e) => format!("✖  {e}"),
        };
        let color = match tr.state {
            TransferState::Failed(_) => colors::danger(),
            TransferState::Done(_) => colors::success(),
            _ => gpui::hsla(0., 0., 0., 0.),
        };
        let tip = if let TransferState::Failed(e) = &tr.state { e.clone() } else { tr.current.clone() };
        // Work on this computer's threads can't be stopped, nor a move (mostly instant renames).
        let stoppable = !matches!(tr.kind, Kind::Zip | Kind::Unzip | Kind::Move) && !local_job && matches!(tr.state, TransferState::Queued | TransferState::Running);
        let icon = match tr.kind {
            Kind::Download => "arrow-down",
            Kind::Upload => "arrow-up",
            Kind::Zip | Kind::Unzip => "archive",
            Kind::Delete => "trash",
            Kind::Move => "folder-open",
            Kind::Copy => "copy",
            Kind::Chmod => "lock",
        };
        QueueLine { id: tr.id, icon, label: tr.label.clone(), text, tip, fraction, color, stoppable }
    }
}

fn queue_row(key: u64, line: &QueueLine, g: &Glass, cx: &mut Context<Shell>) -> impl IntoElement {
    let id = line.id;
    let fill = if line.color.a > 0. { with_alpha_hsla(line.color, 0.35) } else { with_alpha_hsla(g.accent, 0.45) };
    div()
        .id(("fm-q", id as usize))
        .h(px(QUEUE_ROW_H))
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(6.))
        .child(icon(line.icon, 14., g.accent))
        .child(div().w(px(200.)).flex_none().whitespace_nowrap().overflow_hidden().text_ellipsis().text_size(px(12.5)).child(line.label.clone()))
        .child(
            div()
                .id(("fm-q-bar", id as usize))
                .flex_1()
                .min_w_0()
                .h(px(18.))
                .relative()
                .rounded(px(6.))
                .bg(g.hover)
                .overflow_hidden()
                .when(!line.tip.is_empty(), |d| d.tooltip(super::tree::tooltip(line.tip.clone())))
                .child(div().absolute().top_0().left_0().h_full().w(relative(line.fraction)).bg(fill))
                .child(div().absolute().top_0().left_0().size_full().px(px(8.)).flex().items_center().whitespace_nowrap().overflow_hidden().text_ellipsis().text_size(px(11.5)).child(line.text.clone())),
        )
        .when(line.stoppable, |d| {
            d.child(
                div()
                    .id(("fm-q-x", id as usize))
                    .size(px(20.))
                    .flex_none()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(g.hover))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(view) = this.files_mut(key) {
                            view.fm.cancel(id);
                        }
                        cx.notify();
                    }))
                    .child(icon("x", 12., g.muted)),
            )
        })
}

#[allow(clippy::too_many_arguments)]
fn file_row(key: u64, side: Side, position: usize, entry: &crate::sftp::Entry, selected: bool, active: bool, path: String, size: Option<Option<Result<u64, String>>>, with_mode: bool, g: &Glass, t: &Strings, cx: &mut Context<Shell>) -> impl IntoElement {
    let name = entry.name.clone();
    let is_dir = entry.is_dir;
    let hidden = name.starts_with('.') && name.len() > 1;
    let glyph_color = if is_dir { super::tree::glyph_color(g, true) } else { kind_color(g, files::FileKind::of(&name, false, entry.mode)) };
    let glyph_color = if hidden { with_alpha_hsla(glyph_color, glyph_color.a * 0.55) } else { glyph_color };
    let size_text = if !is_dir {
        Some((files::format_size(entry.size, t), g.muted))
    } else {
        size.map(|s| {
            (
                match s {
                    None => "…".to_owned(),
                    Some(Ok(n)) => files::format_size(n, t),
                    Some(Err(_)) => "?".to_owned(),
                },
                with_alpha_hsla(g.accent, 0.85),
            )
        })
    };
    let tip = match &entry.owner {
        Some(owner) if side == Side::Remote => format!("{}  ·  {owner}", files::display_name(&name)),
        _ => path.clone(),
    };
    let fill = if selected { with_alpha_hsla(g.accent, if active { 0.30 } else { 0.18 }) } else { gpui::hsla(0., 0., 0., 0.) };
    let drag = FilesDrag { key, side, names: Vec::new() };
    let (drop_path, import_path) = (path.clone(), path.clone());
    let label = files::display_name(&name);
    let mut row = div()
        .id(("fm-row", position))
        .h(px(ROW_H))
        .w_full()
        .flex()
        .items_center()
        .px(px(6.))
        .rounded(px(6.))
        .bg(fill)
        .when(!selected, |d| d.hover(|s| s.bg(g.hover)))
        .tooltip(super::tree::tooltip(tip))
        // Kept from the background under the rows, whose press clears the selection (Shift, ⌘ / Ctrl lost).
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.row_down(key, side, position, ev, window, cx);
            }),
        )
        .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| this.row_click(key, side, position, ev, cx)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.row_menu(key, side, position, ev, window, cx);
            }),
        )
        .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| this.marquee_to(key, side, position, ev, cx)));
    // Dragged: the rows selected (this one among them once pressed).
    let names_now = Rc::new(std::cell::RefCell::new(drag));
    let _ = names_now;
    row = row.on_drag(FilesDrag { key, side, names: vec![name.clone()] }, move |d, _, _, cx| {
        let label = d.names.first().cloned().unwrap_or_default();
        cx.new(|_| super::islanddrag::DragChip::new(label.into(), d.names.len()))
    });
    if is_dir {
        let accent = g.accent;
        row = row
            .drag_over::<FilesDrag>(move |s, d, _, _| if d.side != side || !d.names.iter().any(|n| drop_path.ends_with(n.as_str())) { s.bg(with_alpha_hsla(accent, 0.35)) } else { s })
            .on_drop(cx.listener({
                let path = path.clone();
                move |this, d: &FilesDrag, _, cx| {
                    cx.stop_propagation();
                    this.files_drop(d, side, Some(path.clone()), cx);
                }
            }))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(with_alpha_hsla(accent, 0.35)))
            .on_drop(cx.listener(move |this, p: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                this.files_import(key, side, p, Some(import_path.clone()), cx);
            }));
    }
    row.child(div().w(px(20.)).flex_none().child(icon(super::tree::glyph(&name, is_dir, false), 15., glyph_color)))
        .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().text_size(px(13.)).child(label))
        .child(div().w(px(80.)).flex_none().flex().justify_end().px(px(4.)).text_size(px(12.)).when_some(size_text, |d, (s, c)| d.text_color(c).child(s)))
        .child(div().w(px(125.)).flex_none().px(px(4.)).text_size(px(12.)).text_color(g.muted).whitespace_nowrap().child(files::format_time(entry.mtime)))
        .when(with_mode, |d| d.child(div().w(px(90.)).flex_none().px(px(4.)).font_family(crate::ui::pane::mono_font()).text_size(px(11.5)).text_color(g.muted).child(entry.mode.map(|m| files::mode_string(m, is_dir)).unwrap_or_default())))
}

/// The search of a side: the field, « in the content », where and how it went, the hits.
#[allow(clippy::too_many_arguments)]
fn search_view(key: u64, side: Side, search: &files::search::Search, field: Entity<Field>, hidden: bool, active: bool, scroll: UniformListScrollHandle, g: &Glass, t: &'static Strings, cx: &mut Context<Shell>) -> AnyElement {
    let content = search.content;
    let bar = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .flex_none()
        .child(div().flex_1().min_w_0().px(px(8.)).py(px(4.)).rounded(px(8.)).bg(g.hover).border_1().border_color(g.accent).text_size(px(13.)).child(field))
        .child(
            div()
                .id(("fm-s-content", ix(side)))
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .text_size(px(12.5))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(view) = this.files_mut(key)
                        && let Some(search) = view.fm.panel(side).search.as_mut()
                    {
                        search.content = !search.content;
                        search.touch();
                        search.focus = true;
                    }
                    cx.notify();
                }))
                .child(checkbox(g, content))
                .child(t.files_search_content),
        )
        .child(icon_button(g, ("fm-s-close", ix(side)), "x", t.files_search_close).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.toggle_search(key, side, window, cx))));
    let dir = search.root.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().filter(|d| !d.is_empty()).unwrap_or(&search.root);
    let mut place = t.files_search_in.replace("{dir}", dir);
    if !hidden {
        place = format!("{place} · {}", t.files_search_skipped);
    }
    let n = search.hits.len();
    let (state, color) = match &search.state {
        SearchState::Idle => (String::new(), g.muted),
        SearchState::Running => (format!("{}  {}", t.files_search_running, if n > 0 { n.to_string() } else { String::new() }), g.accent),
        SearchState::Done { full: true } => (t.files_search_full.replace("{n}", &n.to_string()), gpui::hsla(0.12, 0.8, 0.55, 1.)),
        SearchState::Done { .. } if n == 0 => (t.files_search_none.to_owned(), g.muted),
        SearchState::Done { .. } => (t.files_search_count.replace("{n}", &n.to_string()), g.muted),
        SearchState::Failed(e) => (e.clone(), colors::danger()),
    };
    let status = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .flex_none()
        .text_size(px(11.5))
        .text_color(g.muted)
        .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(place))
        .child(div().text_color(color).child(state));
    let hits: Rc<Vec<(Hit, String, String)>> = Rc::new(
        search
            .hits
            .iter()
            .map(|h| {
                let rel = search.relative(&h.path);
                let (folder, name) = match rel.rfind(['/', '\\']) {
                    Some(cut) => (rel[..cut].to_owned(), rel[cut + 1..].to_owned()),
                    None => (String::new(), rel.to_owned()),
                };
                (h.clone(), folder, name)
            })
            .collect(),
    );
    let selected = search.selected;
    let row_h = if content { HIT_TEXT_H } else { HIT_H };
    let list = uniform_list(
        SharedString::from(format!("fm-hits-{key}-{}", ix(side))),
        n,
        cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
            let g = cx.global::<Look>().glass.clone();
            let _ = this;
            range
                .filter_map(|i| {
                    let (hit, folder, name) = hits.get(i)?.clone();
                    let picked = selected == Some(i);
                    let fill = if picked { with_alpha_hsla(g.accent, if active { 0.30 } else { 0.18 }) } else { gpui::hsla(0., 0., 0., 0.) };
                    let (open, menu_hit) = (hit.clone(), hit.clone());
                    Some(
                        div()
                            .id(("fm-hit", i))
                            .h(px(row_h))
        .w_full()
                            .px(px(6.))
                            .rounded(px(6.))
                            .flex()
                            .flex_col()
                            .justify_center()
                            .bg(fill)
                            .when(!picked, |d| d.hover(|s| s.bg(g.hover)))
                            .tooltip(super::tree::tooltip(hit.path.clone()))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    if ev.click_count >= 2 {
                                        this.files_action(FilesAct::HitOpen(side, open.clone()), window, cx);
                                        this.ensure_search_fields(window, cx);
                                        return;
                                    }
                                    if let Some(view) = this.files_mut(key) {
                                        view.fm.active = side;
                                        if let Some(search) = view.fm.panel(side).search.as_mut() {
                                            search.selected = Some(i);
                                        }
                                    }
                                    cx.notify();
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                    let t = this.config.settings.language.strings();
                                    let item = |label: &str, act: FilesAct| Entry::Item { label: label.to_owned(), hint: String::new(), enabled: true, action: PaneAction::Files(act), checked: None, mono: false };
                                    let mut entries = vec![item(t.open, FilesAct::HitOpen(side, menu_hit.clone())), item(t.files_search_reveal, FilesAct::HitReveal(side, menu_hit.clone())), item(t.files_copy_path, FilesAct::CopyPath(menu_hit.path.clone()))];
                                    if side == Side::Local {
                                        entries.push(item(t.open_location, FilesAct::Reveal(menu_hit.path.clone())));
                                    }
                                    this.menu = Some(Menu::new(ev.position, entries));
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(icon(super::tree::glyph(&name, hit.is_dir, false), 15., super::tree::glyph_color(&g, hit.is_dir)))
                                    .child(div().text_size(px(13.)).whitespace_nowrap().child(files::display_name(&name)))
                                    .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().text_size(px(11.5)).text_color(g.muted).child(files::display_name(&folder))),
                            )
                            .when_some(hit.line.clone(), |d, (number, line)| {
                                d.child(
                                    div()
                                        .pl(px(21.))
                                        .flex()
                                        .gap(px(8.))
                                        .font_family(crate::ui::pane::mono_font())
                                        .text_size(px(11.5))
                                        .child(div().text_color(with_alpha_hsla(g.accent, 0.9)).child(number.to_string()))
                                        .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().text_color(g.muted).child(line)),
                                )
                            })
                            .into_any_element(),
                    )
                })
                .collect()
        }),
    )
    .track_scroll(scroll)
    .flex_1();
    div().flex_1().min_h_0().flex().flex_col().gap(px(6.)).child(bar).child(status).child(div().h(px(1.)).flex_none().bg(g.edge)).child(list).into_any_element()
}

/// The permissions: the rwx grid, the special bits, the value, recursively.
fn chmod_view(edit: &PermEdit, field: Option<gpui::Div>, g: &Glass, t: &'static Strings, cx: &mut Context<Shell>) -> AnyElement {
    let what = if edit.names.len() == 1 { edit.names[0].clone() } else { t.files_n_items.replace("{n}", &edit.names.len().to_string()) };
    let tri_box = |bit: usize, label: &str| {
        let tri = edit.bits[bit];
        div()
            .id(("fm-bit", bit))
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .text_size(px(12.5))
            .when(tri == Tri::Mixed, |d| d.tooltip(super::tree::tooltip(t.perm_mixed)))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.chmod_toggle(bit, cx)))
            .child(
                div()
                    .size(px(16.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(g.edge)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.))
                    .when(tri == Tri::On, |d| d.bg(g.accent).text_color(g.on_accent).child("✓"))
                    .when(tri == Tri::Mixed, |d| d.bg(with_alpha_hsla(g.accent, 0.4)).child("–")),
            )
            .when(!label.is_empty(), |d| d.child(label.to_owned()))
    };
    let cell = |w: f32| div().w(px(w)).flex_none();
    let mut grid = div().flex().flex_col().gap(px(8.)).child(div().flex().child(cell(110.)).children([t.files_read, t.files_write, t.files_exec].map(|h| cell(80.).text_size(px(12.5)).text_color(g.muted).child(h))));
    for (row, who) in [t.files_owner, t.files_group, t.files_others].into_iter().enumerate() {
        grid = grid.child(div().flex().items_center().child(cell(110.).text_size(px(13.)).child(who)).children((0..3).map(|k| cell(80.).child(tri_box(row * 3 + k, "")))));
    }
    grid = grid.child(div().flex().items_center().child(cell(110.).text_size(px(13.)).child(t.perm_special)).children(["setuid", "setgid", "sticky"].into_iter().enumerate().map(|(k, label)| cell(80.).child(tri_box(9 + k, label)))));
    let mode = (!edit.bits.contains(&Tri::Mixed)).then(|| files::mode_string(edit.change().set, false));
    let (hint, hint_color) = if edit.invalid { (t.perm_invalid, colors::danger()) } else { (t.perm_hint, g.muted) };
    let recursive = edit.recursive;
    let scope = edit.scope;
    let radio = |label: &str, value: Scope| {
        div()
            .id(SharedString::from(format!("fm-scope-{value:?}")))
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .text_size(px(12.5))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(Dialog::Chmod { edit, .. }) = this.tabs.get_mut(this.active).and_then(|t| t.files.as_mut()).and_then(|v| v.fm.dialog.as_mut()) {
                    edit.scope = value;
                }
                cx.notify();
            }))
            .child(div().size(px(14.)).rounded_full().border_1().border_color(g.edge).flex().items_center().justify_center().when(scope == value, |d| d.child(div().size(px(8.)).rounded_full().bg(g.accent))))
            .child(label.to_owned())
    };
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(div().font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).text_color(g.muted).child(what))
        .when_some(edit.owner.clone(), |d, owner| d.child(div().text_size(px(12.)).text_color(g.muted).child(t.perm_owned_by.replace("{owner}", &owner))))
        .child(grid)
        .child(div().flex().items_center().gap(px(8.)).child(div().text_size(px(13.)).child(t.files_octal)).child(div().w(px(130.)).font_family(crate::ui::pane::mono_font()).children(field)).when_some(mode, |d, m| d.child(div().font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).text_color(g.muted).child(m))))
        .child(div().text_size(px(11.5)).text_color(hint_color).child(hint))
        .when(edit.any_dir, |d| {
            d.child(
                div()
                    .id("fm-recursive")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(Dialog::Chmod { edit, .. }) = this.tabs.get_mut(this.active).and_then(|t| t.files.as_mut()).and_then(|v| v.fm.dialog.as_mut()) {
                            edit.recursive = !edit.recursive;
                        }
                        cx.notify();
                    }))
                    .child(checkbox(g, recursive))
                    .child(t.files_recursive),
            )
            .when(recursive, |d| d.child(div().pl(px(24.)).flex().gap(px(14.)).child(radio(t.perm_scope_all, Scope::All)).child(radio(t.perm_scope_files, Scope::Files)).child(radio(t.perm_scope_dirs, Scope::Dirs))))
        })
        .into_any_element()
}

fn checkbox(g: &Glass, on: bool) -> gpui::Div {
    div().size(px(16.)).flex_none().rounded(px(5.)).border_1().border_color(g.edge).when(on, |d| d.bg(g.accent).text_color(g.on_accent).flex().items_center().justify_center().text_size(px(11.)).child("✓"))
}

fn chip(g: &Glass, id: impl Into<gpui::ElementId>, label: &str) -> gpui::Stateful<gpui::Div> {
    div().id(id).px(px(12.)).py(px(5.)).rounded_full().flex_none().cursor_pointer().text_size(px(12.5)).bg(g.hover).border_1().border_color(g.edge).hover(|s| s.bg(g.picked)).child(label.to_owned())
}

fn icon_button(g: &Glass, id: impl Into<gpui::ElementId>, glyph: &'static str, tip: &'static str) -> gpui::Stateful<gpui::Div> {
    div().id(id).size(px(26.)).flex_none().rounded(px(8.)).flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(g.hover)).tooltip(super::tree::tooltip(tip)).child(icon(glyph, 14., g.muted))
}

/// The color of a file's kind, as egui's icons have.
fn kind_color(g: &Glass, kind: files::FileKind) -> gpui::Hsla {
    use files::FileKind as K;
    let ansi = |h: f32| gpui::hsla(h, 0.55, if g.dark { 0.65 } else { 0.42 }, 1.);
    match kind {
        K::Folder => with_alpha_hsla(g.accent, 0.85),
        K::Image => ansi(0.83),
        K::Video => ansi(0.0),
        K::Audio => ansi(0.5),
        K::Archive => ansi(0.12),
        K::Code => ansi(0.6),
        K::Script => ansi(0.33),
        K::Config => ansi(0.15),
        K::Document => ansi(0.97),
        K::Database => ansi(0.52),
        K::Key => ansi(0.1),
        K::Text | K::Other => g.muted,
    }
}
