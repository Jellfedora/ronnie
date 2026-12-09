//! The island's « Fichiers » panel: this computer's folders as a tree from a root folder (the folder of
//! the local tab shown, as in VS Code), with a search through it. Text files open in Ronnie's editor,
//! documents with their program. See app/tree.rs for the egui one.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{AnyElement, ClickEvent, Context, DragMoveEvent, Entity, ExternalPaths, FontWeight, MouseButton, MouseDownEvent, PathPromptOptions, Subscription, Window, div, prelude::*, px};

use super::panebar::{Entry, Menu, PaneAction};
use super::sftpview::FilesView;
use super::{Shell, with_alpha_hsla};
use crate::files::TreeOp;
use crate::ui::colors::Glass;
use crate::ui::field::{Field, FieldEvent};

const ROW_H: f32 = 24.;
const INDENT: f32 = 12.;
/// A search stops there.
const MAX_RESULTS: usize = 500;
/// Folders listed again after that long, to show what changed on disk.
const RELIST: Duration = Duration::from_secs(3);
/// The search starts once typing pauses that long.
const TYPING_PAUSE: Duration = Duration::from_millis(250);
/// A closed folder held under something dragged that long opens.
const SPRING: Duration = Duration::from_millis(800);

/// Items of the tree dragged (they share a folder).
#[derive(Clone)]
pub(super) struct TreeDrag(Vec<PathBuf>);

/// What the island shows under Local: the tabs, the files of the tab shown, or its git changes.
#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum Panel {
    #[default]
    Tabs,
    Files,
    Git,
    /// The databases of this computer.
    Bases,
}

#[derive(Clone)]
struct Item {
    name: String,
    is_dir: bool,
    is_link: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum NamingKind {
    NewFile,
    NewFolder,
    Rename,
}

/// A new file or folder in folder `path`, or item `path` renamed, its name typed in `field`.
struct Naming {
    kind: NamingKind,
    path: PathBuf,
    field: Entity<Field>,
    _sub: Subscription,
}

/// A search through the folders under the root, on its own thread.
struct Search {
    query: String,
    root: PathBuf,
    found: Arc<Mutex<Vec<(PathBuf, bool)>>>,
    done: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What a menu of the tree asks.
#[derive(Clone)]
pub(super) enum TreeAction {
    /// Done by the tree's file manager, as from a local panel (moving, archives, permissions...).
    Op(TreeOp),
    Open(PathBuf),
    Launch(PathBuf, Option<crate::openwith::App>),
    Edit(PathBuf),
    Terminal(PathBuf),
    SearchIn(Option<PathBuf>),
    SetRoot(Option<PathBuf>),
    PickRoot,
    RootFromTerminal,
    New(PathBuf, NamingKind),
    Rename(PathBuf),
    ShowInTree(PathBuf),
    CopyPaths(Vec<PathBuf>, bool),
    Reveal(PathBuf),
    Delete(Vec<PathBuf>),
    Refresh,
    CollapseAll,
}

/// The tree's state.
#[derive(Default)]
pub(super) struct FileTree {
    pub(super) expanded: HashSet<PathBuf>,
    listings: HashMap<PathBuf, (Instant, Vec<Item>)>,
    /// The item last clicked (where a Shift+click range starts).
    selected: Option<PathBuf>,
    /// The items selected (⌘ click, Shift+click): what a right click acts on.
    picked: HashSet<PathBuf>,
    /// The rows in the order last drawn (for Shift+click).
    order: Vec<PathBuf>,
    query: Option<Entity<Field>>,
    _query_sub: Option<Subscription>,
    /// When the query last changed: searched once typing pauses.
    typed: Option<Instant>,
    search: Option<Search>,
    naming: Option<Naming>,
    error: Option<String>,
    /// The folder searched, picked by a right click (None: the root).
    scope: Option<PathBuf>,
    /// The root last shown: another one (another tab) starts a new search.
    root_seen: Option<PathBuf>,
    /// The search is followed (its results drawn as they come).
    watching: bool,
    /// A file manager of this computer, out of sight, doing what the menus and drops ask with its
    /// dialogs.
    pub(super) ops: Option<Box<FilesView>>,
    /// Its readings of folders when last looked: the tree lists them again when they change.
    ops_readings: u64,
    /// The closed folder under what is dragged, since when (it opens after `SPRING`).
    spring: Option<(PathBuf, Instant)>,
}

fn home_dir() -> PathBuf {
    directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf()).unwrap_or_else(|| PathBuf::from("/"))
}

/// The items of `dir`: folders first, then by name (case aside).
fn read_items(dir: &Path) -> Vec<Item> {
    let mut items: Vec<Item> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_link = entry.file_type().is_ok_and(|t| t.is_symlink());
            // A link to a folder unfolds as one.
            let is_dir = entry.path().is_dir();
            Item { name, is_dir, is_link }
        })
        .collect();
    items.sort_by_cached_key(|i| (!i.is_dir, i.name.to_lowercase()));
    items
}

/// Folders a search doesn't go into: too big, and never what is looked for.
fn skipped(name: &str) -> bool {
    matches!(name, ".git" | "node_modules")
}

fn start_search(root: PathBuf, query: String) -> Search {
    let found = Arc::new(Mutex::new(Vec::new()));
    let (done, stop) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let (out, finished, stopped, from) = (found.clone(), done.clone(), stop.clone(), root.clone());
    std::thread::spawn(move || {
        // Breadth first: the nearest first.
        let mut queue = VecDeque::from([from]);
        'walk: while let Some(dir) = queue.pop_front() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                if stopped.load(Ordering::Relaxed) {
                    return;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
                if skipped(&name) {
                    continue;
                }
                let lower = name.to_lowercase();
                if words.iter().all(|w| lower.contains(w.as_str())) {
                    let mut found = out.lock().unwrap_or_else(|e| e.into_inner());
                    found.push((entry.path(), is_dir));
                    if found.len() >= MAX_RESULTS {
                        break 'walk;
                    }
                }
                if is_dir {
                    queue.push_back(entry.path());
                }
            }
        }
        finished.store(true, Ordering::Relaxed);
    });
    Search { query, root, found, done, stop }
}

impl FileTree {
    fn items(&mut self, dir: &Path) -> Vec<Item> {
        match self.listings.get(dir) {
            Some((at, items)) if at.elapsed() < RELIST => items.clone(),
            _ => {
                let items = read_items(dir);
                self.listings.insert(dir.to_path_buf(), (Instant::now(), items.clone()));
                items
            }
        }
    }

    /// Unfolds the folders down to `path` and selects it.
    fn show(&mut self, root: &Path, path: &Path) {
        let mut dir = path.parent();
        while let Some(d) = dir.filter(|d| d.starts_with(root) && *d != root) {
            self.expanded.insert(d.to_path_buf());
            dir = d.parent();
        }
        self.selected = Some(path.to_path_buf());
        self.picked = HashSet::from([path.to_path_buf()]);
    }
}

/// A row to draw: an item at a depth, or the field of a new item.
enum Row {
    Item { path: PathBuf, item: Item, depth: usize, open: bool, folder: Option<String> },
    Naming { depth: usize, folder: bool },
    Note(String),
}

/// A file's icon, from its kind.
pub(super) fn glyph(name: &str, is_dir: bool, open: bool) -> &'static str {
    if is_dir {
        return if open { "folder-open" } else { "folder" };
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "heic" => "image",
        "zip" | "gz" | "tgz" | "tar" | "7z" | "rar" | "xz" | "bz2" => "archive",
        "pdf" | "md" | "txt" => "file-text",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => "music",
        "mp4" | "mov" | "mkv" | "webm" | "avi" => "video",
        "lock" => "lock",
        _ => "file",
    }
}

/// The color of a file's icon: folders in the accent, the rest muted.
pub(super) fn glyph_color(g: &Glass, is_dir: bool) -> gpui::Hsla {
    if is_dir { with_alpha_hsla(g.accent, 0.9) } else { g.muted }
}

impl Shell {
    /// The folder the tree starts from: the folder of the local tab shown, else the one chosen, else
    /// home.
    pub(super) fn tree_root(&mut self, cx: &gpui::App) -> PathBuf {
        if let Some(tab) = self.tabs.get_mut(self.active).filter(|t| t.ssh.is_none() && t.db.is_none()) {
            if let Some(root) = tab.root.as_ref().filter(|r| r.is_dir()) {
                return root.clone();
            }
            let first = tab.layout.first_leaf();
            let found = tab.cwds.get(&first).cloned().or_else(|| tab.panes.get(&first).and_then(|p| p.read(cx).term.cwd())).filter(|d| d.is_dir());
            // Fixed the first time it shows (then changed from the tree's menu).
            if let Some(root) = found {
                tab.root = Some(root.clone());
                return root;
            }
        }
        self.config.settings.files_root.as_ref().map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(home_dir)
    }

    /// The local terminal in front: its folder.
    fn terminal_dir(&self, cx: &gpui::App) -> Option<PathBuf> {
        let tab = self.tabs.get(self.active).filter(|t| t.ssh.is_none() && t.db.is_none())?;
        tab.panes.get(&tab.focused).and_then(|p| p.read(cx).term.cwd())
    }

    fn tree_query(&self, cx: &gpui::App) -> String {
        self.tree.query.as_ref().map(|f| f.read(cx).text().trim().to_owned()).unwrap_or_default()
    }

    /// The search field, made the first time.
    fn tree_query_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<Field> {
        if let Some(f) = &self.tree.query {
            return f.clone();
        }
        let t = self.config.settings.language.strings();
        let field = cx.new(|cx| Field::new(format!("🔍  {}", t.tree_search), cx));
        let sub = cx.subscribe_in(&field, window, |this, field, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Changed => {
                this.tree.typed = Some(Instant::now());
                this.watch_search(cx);
                cx.notify();
            }
            FieldEvent::Cancel => {
                // Once empty, the root again.
                if field.read(cx).text().is_empty() {
                    this.tree.scope = None;
                    this.focus_pane(window, cx);
                }
                field.update(cx, |f, cx| f.set_text("", cx));
                this.tree.search = None;
                cx.notify();
            }
            _ => {}
        });
        self.tree.query = Some(field.clone());
        self.tree._query_sub = Some(sub);
        field
    }

    /// Redraws while a search is waited for or runs.
    fn watch_search(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.tree.watching, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(150)).await;
                let going = this
                    .update(cx, |this, cx| {
                        cx.notify();
                        let waiting = this.tree.typed.is_some_and(|at| at.elapsed() < TYPING_PAUSE * 2);
                        let running = this.tree.search.as_ref().is_some_and(|s| !s.done.load(Ordering::Relaxed));
                        let going = waiting || running;
                        if !going {
                            this.tree.watching = false;
                        }
                        going
                    })
                    .unwrap_or(false);
                if !going {
                    break;
                }
            }
        })
        .detach();
    }

    /// The rows of the tree, or of what the search found.
    fn tree_rows(&mut self, root: &Path, query: &str) -> Vec<Row> {
        let t = self.config.settings.language.strings();
        let mut rows = Vec::new();
        if !query.is_empty() {
            let base = self.tree.scope.clone().filter(|d| d.is_dir() && d.starts_with(root)).unwrap_or_else(|| root.to_path_buf());
            let stale = self.tree.search.as_ref().is_none_or(|s| s.query != query || s.root != base);
            if stale && self.tree.typed.is_none_or(|at| at.elapsed() >= TYPING_PAUSE) {
                self.tree.search = Some(start_search(base.clone(), query.to_owned()));
            }
            let Some(search) = &self.tree.search else { return rows };
            let found = search.found.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let done = search.done.load(Ordering::Relaxed);
            let note = if !done {
                Some(t.tree_searching.to_owned())
            } else if found.is_empty() {
                Some(t.tree_no_result.to_owned())
            } else if found.len() >= MAX_RESULTS {
                Some(t.tree_first_results.replace("{n}", &MAX_RESULTS.to_string()))
            } else {
                None
            };
            for (path, is_dir) in found {
                let item = Item { name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), is_dir, is_link: false };
                let folder = path.parent().and_then(|p| p.strip_prefix(&base).ok()).map(|p| p.display().to_string()).unwrap_or_default();
                rows.push(Row::Item { path, item, depth: 0, open: false, folder: Some(folder) });
            }
            rows.extend(note.map(Row::Note));
            return rows;
        }
        self.tree.search = None;
        let new_in = |tree: &FileTree, dir: &Path| tree.naming.as_ref().filter(|n| n.kind != NamingKind::Rename && n.path == dir).map(|n| n.kind == NamingKind::NewFolder);
        if let Some(folder) = new_in(&self.tree, root) {
            rows.push(Row::Naming { depth: 0, folder });
        }
        let mut stack: Vec<(PathBuf, Item, usize)> = self.tree.items(root).into_iter().rev().map(|i| (root.join(&i.name), i, 0)).collect();
        if stack.is_empty() {
            rows.push(Row::Note(t.tree_empty.to_owned()));
        }
        while let Some((path, item, depth)) = stack.pop() {
            let open = item.is_dir && self.tree.expanded.contains(&path);
            if open {
                let children = self.tree.items(&path);
                stack.extend(children.into_iter().rev().map(|i| (path.join(&i.name), i, depth + 1)));
            }
            let naming = if open { new_in(&self.tree, &path) } else { None };
            rows.push(Row::Item { path, item, depth, open, folder: None });
            if let Some(folder) = naming {
                rows.push(Row::Naming { depth: depth + 1, folder });
            }
        }
        rows
    }

    /// The panel: the root's name and its buttons, the search field, then the tree (or what the
    /// search found).
    pub(super) fn files_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let g = cx.global::<crate::ui::Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let root = self.tree_root(cx);
        if self.tree.root_seen.as_ref() != Some(&root) {
            self.tree.root_seen = Some(root.clone());
            if let Some(f) = &self.tree.query {
                f.update(cx, |f, cx| f.set_text("", cx));
            }
            self.tree.search = None;
            self.tree.scope = None;
        }
        let field = self.tree_query_field(window, cx);
        let query = self.tree_query(cx);
        let rows = self.tree_rows(&root, &query);
        self.tree.order = rows.iter().filter_map(|r| if let Row::Item { path, .. } = r { Some(path.clone()) } else { None }).collect();

        let name = root.file_name().map(|n| n.to_string_lossy().to_uppercase()).unwrap_or_else(|| root.display().to_string());
        let target = match &self.tree.selected {
            Some(p) if p.is_dir() => p.clone(),
            Some(p) => p.parent().map(Path::to_path_buf).unwrap_or_else(|| root.clone()),
            None => root.clone(),
        };
        let (plus_target, more_terminal) = (target.clone(), self.terminal_dir(cx).is_some());
        let header = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(4.))
            .child(div().flex_1().min_w_0().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(g.muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(name))
            .child(tree_button(&g, "tree-plus", "plus").on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                let t = this.config.settings.language.strings();
                let entries = vec![
                    Entry::item_owned(t.files_new_file.to_owned(), PaneAction::Tree(TreeAction::New(plus_target.clone(), NamingKind::NewFile))),
                    Entry::item_owned(t.files_new_folder.to_owned(), PaneAction::Tree(TreeAction::New(plus_target.clone(), NamingKind::NewFolder))),
                ];
                this.menu = Some(Menu::new(ev.position(), entries));
                cx.notify();
            })))
            .child(tree_button(&g, "tree-refresh", "refresh").tooltip(tooltip(t.files_refresh)).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.tree_action(TreeAction::Refresh, window, cx))))
            .child(tree_button(&g, "tree-collapse", "fold").tooltip(tooltip(t.tree_collapse)).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.tree_action(TreeAction::CollapseAll, window, cx))))
            .child(tree_button(&g, "tree-more", "more").on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                let t = this.config.settings.language.strings();
                let mut entries = vec![Entry::item_owned(format!("📁  {}", t.tree_choose_root), PaneAction::Tree(TreeAction::PickRoot))];
                if more_terminal {
                    entries.push(Entry::item_owned(format!(">_  {}", t.tree_terminal_root), PaneAction::Tree(TreeAction::RootFromTerminal)));
                }
                entries.push(Entry::item_owned(format!("⌂  {}", t.tree_home_root), PaneAction::Tree(TreeAction::SetRoot(None))));
                this.menu = Some(Menu::new(ev.position(), entries));
                cx.notify();
            })));

        // Searched in a folder picked, while it is there.
        let scope = self.tree.scope.clone().filter(|d| d.is_dir() && d.starts_with(&root));
        let scope_chip = scope.as_ref().and_then(|d| d.file_name()).map(|n| {
            let label = format!("📁  {}", t.tree_searching_in.replace("{name}", &n.to_string_lossy()));
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(6.))
                .text_size(px(11.5))
                .text_color(g.accent)
                .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(label))
                .child(tree_button(&g, "tree-scope-close", "x").tooltip(tooltip(t.tree_search_everywhere)).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.tree_action(TreeAction::SearchIn(None), window, cx))))
        });
        let error = self.tree.error.clone().map(|e| div().px(px(6.)).text_size(px(11.5)).text_color(crate::ui::colors::danger()).child(format!("⚠ {e}")));
        // Archives and copies going on in the background.
        let working = self.tree.ops.as_ref().is_some_and(|v| v.fm.working()).then(|| div().px(px(6.)).text_size(px(11.5)).text_color(g.muted).child(format!("⏳  {}", t.tree_working)));

        let row_els: Vec<AnyElement> = rows.into_iter().enumerate().map(|(i, row)| self.tree_row_el(i, row, &root, &g, cx)).collect();
        let blank_root = root.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .flex_1()
            .min_h_0()
            .child(header)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .pl(px(8.))
                    .pr(px(4.))
                    .py(px(4.))
                    .rounded(px(10.))
                    .bg(g.hover)
                    .border_1()
                    .border_color(g.edge)
                    .text_size(px(13.))
                    .child(div().flex_1().min_w_0().child(field.clone()))
                    // Something typed: a cross empties it.
                    .when(!query.is_empty(), |d| {
                        d.child(
                            div()
                                .id("tree-query-clear")
                                .size(px(18.))
                                .flex_none()
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(g.picked))
                                .child(crate::ui::icons::icon("x", 12., g.muted))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    field.update(cx, |f, cx| f.set_text("", cx));
                                    this.tree.search = None;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .children(scope_chip)
            .children(working)
            .children(error)
            .child(
                div()
                    .id("tree-rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(row_els)
                    // Off the rows: a new item in the root, as in VS Code.
                    .on_drag_move::<TreeDrag>(cx.listener(|this, ev: &DragMoveEvent<TreeDrag>, window, cx| {
                        let drag = ev.drag(cx).clone();
                        this.tree_drag_out(&drag, ev.event.position, window, cx);
                    }))
                    .child(div().id("tree-blank").flex_1().min_h(px(ROW_H))
                        .drag_over::<TreeDrag>(|s, _, _, cx| s.bg(with_alpha_hsla(cx.global::<crate::ui::Look>().glass.accent, 0.12)).rounded(px(6.)))
                        .drag_over::<ExternalPaths>(|s, _, _, cx| s.bg(with_alpha_hsla(cx.global::<crate::ui::Look>().glass.accent, 0.12)).rounded(px(6.)))
                        .on_drop(cx.listener({
                            let r = root.clone();
                            move |this, d: &TreeDrag, window, cx| {
                                let copy = window.modifiers().alt;
                                this.tree_drop(d.0.clone(), r.clone(), copy, true, window, cx);
                            }
                        }))
                        .on_drop(cx.listener({
                            let r = root.clone();
                            move |this, p: &ExternalPaths, window, cx| this.tree_drop(p.paths().to_vec(), r.clone(), true, false, window, cx)
                        }))
                        .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            let t = this.config.settings.language.strings();
                            let r = blank_root.clone();
                            let entries = vec![
                                Entry::item_owned(t.files_new_file.to_owned(), PaneAction::Tree(TreeAction::New(r.clone(), NamingKind::NewFile))),
                                Entry::item_owned(t.files_new_folder.to_owned(), PaneAction::Tree(TreeAction::New(r.clone(), NamingKind::NewFolder))),
                                Entry::Separator,
                                Entry::item_owned(format!(">_  {}", t.tree_open_terminal), PaneAction::Tree(TreeAction::Terminal(r))),
                                Entry::item_owned(t.files_refresh.to_owned(), PaneAction::Tree(TreeAction::Refresh)),
                            ];
                            this.menu = Some(Menu::new(ev.position, entries));
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    fn tree_row_el(&self, i: usize, row: Row, root: &Path, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let base = div().id(("tree-row", i)).h(px(ROW_H)).flex_none().flex().items_center().rounded(px(6.)).text_size(px(13.));
        match row {
            Row::Note(text) => base.px(px(10.)).text_size(px(12.)).text_color(g.muted).child(text).into_any_element(),
            Row::Naming { depth, folder } => {
                let field = self.tree.naming.as_ref().map(|n| n.field.clone());
                base.pl(px(6. + depth as f32 * INDENT + 14.))
                    .gap(px(6.))
                    .child(crate::ui::icons::icon(if folder { "folder" } else { "file" }, 15., glyph_color(g, folder)))
                    .child(div().flex_1().min_w_0().px(px(4.)).rounded(px(5.)).border_1().border_color(g.accent).children(field))
                    .into_any_element()
            }
            Row::Item { path, item, depth, open, folder } => {
                let selected = self.tree.picked.contains(&path) || (self.tree.picked.is_empty() && self.tree.selected.as_deref() == Some(path.as_path()));
                let renaming = self.tree.naming.as_ref().filter(|n| n.kind == NamingKind::Rename && n.path == path).map(|n| n.field.clone());
                let hidden = item.name.starts_with('.');
                let color = if selected { g.text } else if hidden { with_alpha_hsla(g.muted, 0.7) } else { with_alpha_hsla(g.text, 0.85) };
                let guides = (0..depth).map(|level| div().absolute().top_0().bottom_0().left(px(12. + level as f32 * INDENT)).w(px(1.)).bg(g.edge));
                let chevron = (item.is_dir && folder.is_none()).then_some(if open { "chevron-down" } else { "chevron-right" });
                let (click_path, menu_path, is_dir, searched, root) = (path.clone(), path.clone(), item.is_dir, folder.is_some(), root.to_path_buf());
                // A folder's size, once counted.
                let t = self.config.settings.language.strings();
                let size = self.tree.ops.as_ref().and_then(|v| v.fm.local_size(&path)).map(|s| match s {
                    None => "…".to_owned(),
                    Some(Ok(n)) => crate::files::format_size(*n, t),
                    Some(Err(_)) => "?".to_owned(),
                });
                // Where something dropped on it goes: this folder, or the one this file is in.
                let into = if item.is_dir { path.clone() } else { path.parent().map(Path::to_path_buf).unwrap_or_default() };
                let targets = self.tree_targets(&path);
                let closed = item.is_dir && !open && folder.is_none();
                let accent = g.accent;
                let name_el: AnyElement = match renaming {
                    Some(field) => div().flex_1().min_w_0().px(px(4.)).rounded(px(5.)).border_1().border_color(g.accent).child(field).into_any_element(),
                    None => div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_baseline()
                        .gap(px(8.))
                        .overflow_hidden()
                        .child(div().flex_none().max_w_full().whitespace_nowrap().overflow_hidden().text_ellipsis().text_color(color).when(item.is_link, |d| d.italic()).child(item.name.clone()))
                        .when_some(folder.filter(|f| !f.is_empty()), |d, f| d.child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().text_size(px(11.)).text_color(with_alpha_hsla(g.muted, 0.7)).child(f)))
                        .into_any_element(),
                };
                base.relative()
                    .pl(px(6. + depth as f32 * INDENT))
                    .pr(px(6.))
                    .gap(px(4.))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(with_alpha_hsla(g.accent, 0.18)))
                    .when(!selected, |d| d.hover(|s| s.bg(g.hover)))
                    .children(guides)
                    .child(div().w(px(14.)).flex_none().flex().justify_center().children(chevron.map(|c| crate::ui::icons::icon(c, 12., g.muted))))
                    .child(crate::ui::icons::icon(glyph(&item.name, item.is_dir, open), 15., glyph_color(g, item.is_dir)))
                    .child(name_el)
                    .when_some(size, |d, size| d.child(div().flex_none().text_size(px(11.)).text_color(with_alpha_hsla(g.accent, 0.85)).child(size)))
                    .tooltip(tooltip(path.display().to_string()))
                    .on_drag(TreeDrag(targets), |d, _, _, cx| {
                        let label = d.0.first().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        cx.new(|_| super::islanddrag::DragChip::new(label.into(), d.0.len()))
                    })
                    .drag_over::<TreeDrag>({
                        let into = into.clone();
                        move |s, d, _, _| if d.0.iter().any(|p| into.starts_with(p) || p.parent() == Some(into.as_path())) { s } else { s.bg(with_alpha_hsla(accent, 0.3)) }
                    })
                    .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(with_alpha_hsla(accent, 0.3)))
                    .on_drop(cx.listener({
                        let into = into.clone();
                        move |this, d: &TreeDrag, window, cx| {
                            cx.stop_propagation();
                            let copy = window.modifiers().alt;
                            this.tree_drop(d.0.clone(), into.clone(), copy, true, window, cx);
                        }
                    }))
                    .on_drop(cx.listener({
                        let into = into.clone();
                        move |this, p: &ExternalPaths, window, cx| {
                            cx.stop_propagation();
                            this.tree_drop(p.paths().to_vec(), into.clone(), true, false, window, cx);
                        }
                    }))
                    .on_drag_move::<TreeDrag>(cx.listener({
                        let path = path.clone();
                        move |this, ev: &DragMoveEvent<TreeDrag>, _, cx| {
                            if ev.bounds.contains(&ev.event.position) {
                                this.tree_spring(&path, closed, cx);
                            }
                        }
                    }))
                    .on_drag_move::<ExternalPaths>(cx.listener({
                        let path = path.clone();
                        move |this, ev: &DragMoveEvent<ExternalPaths>, _, cx| {
                            if ev.bounds.contains(&ev.event.position) {
                                this.tree_spring(&path, closed, cx);
                            }
                        }
                    }))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| this.tree_click(&click_path, is_dir, searched, ev, window, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            this.open_tree_menu(&menu_path, is_dir, searched, &root, ev.position);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .into_any_element()
            }
        }
    }

    fn tree_click(&mut self, path: &Path, is_dir: bool, searched: bool, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.modifiers();
        let tree = &mut self.tree;
        if ev.click_count() >= 2 {
            // A folder of the tree unfolds on the first click; one found by the search is shown in the tree.
            if !is_dir {
                self.tree_action(TreeAction::Open(path.to_path_buf()), window, cx);
            } else if searched {
                self.tree_action(TreeAction::ShowInTree(path.to_path_buf()), window, cx);
            }
            return;
        }
        if m.shift {
            let at = |q: &Path| tree.order.iter().position(|o| o == q);
            if let (Some(a), Some(b)) = (tree.selected.as_deref().and_then(at), at(path)) {
                tree.picked = tree.order[a.min(b)..=a.max(b)].iter().cloned().collect();
                cx.notify();
                return;
            }
            tree.picked = HashSet::from([path.to_path_buf()]);
        } else if m.platform || (cfg!(not(target_os = "macos")) && m.control) {
            // The one picked alone so far joins the selection.
            if tree.picked.is_empty()
                && let Some(s) = &tree.selected
            {
                tree.picked.insert(s.clone());
            }
            if !tree.picked.remove(path) {
                tree.picked.insert(path.to_path_buf());
            }
        } else {
            tree.picked = HashSet::from([path.to_path_buf()]);
            if is_dir && !searched && !tree.expanded.remove(path) {
                tree.expanded.insert(path.to_path_buf());
                // Listed afresh on the way in.
                tree.listings.remove(path);
            }
        }
        tree.selected = Some(path.to_path_buf());
        cx.notify();
    }

    /// What a right click on `path` acts on: the selection when it is in it and its items share a
    /// folder, else `path` alone.
    fn tree_targets(&self, path: &Path) -> Vec<PathBuf> {
        let picked = &self.tree.picked;
        if picked.len() > 1 && picked.contains(path) && picked.iter().all(|p| p.parent() == path.parent()) {
            let mut items: Vec<PathBuf> = picked.iter().cloned().collect();
            items.sort_by_key(|p| self.tree.order.iter().position(|o| o == p).unwrap_or(usize::MAX));
            items
        } else {
            vec![path.to_path_buf()]
        }
    }

    fn open_tree_menu(&mut self, path: &Path, is_dir: bool, searched: bool, root: &Path, at: gpui::Point<gpui::Pixels>) {
        let t = self.config.settings.language.strings();
        // A right click outside the selection: on this item alone.
        if !self.tree.picked.contains(path) {
            self.tree.picked = HashSet::from([path.to_path_buf()]);
            self.tree.selected = Some(path.to_path_buf());
        }
        let targets = self.tree_targets(path);
        let several = targets.len() > 1;
        let p = path.to_path_buf();
        let tree = |a: TreeAction| PaneAction::Tree(a);
        let mut entries = Vec::new();
        if several {
            entries.push(Entry::Note(t.tree_items.replace("{n}", &targets.len().to_string())));
        } else if is_dir {
            entries.push(Entry::item_owned(t.files_new_file.to_owned(), tree(TreeAction::New(p.clone(), NamingKind::NewFile))));
            entries.push(Entry::item_owned(t.files_new_folder.to_owned(), tree(TreeAction::New(p.clone(), NamingKind::NewFolder))));
            entries.push(Entry::Separator);
            entries.push(Entry::item_owned(format!("🔍  {}", t.tree_search_here), tree(TreeAction::SearchIn(Some(p.clone())))));
            entries.push(Entry::item_owned(format!(">_  {}", t.tree_open_terminal), tree(TreeAction::Terminal(p.clone()))));
            entries.push(Entry::item_owned(t.tree_set_root.to_owned(), tree(TreeAction::SetRoot(Some(p.clone())))));
        } else {
            entries.push(Entry::item_owned(t.open.to_owned(), tree(TreeAction::Open(p.clone()))));
            let mut with: Vec<Entry> = crate::openwith::apps_for(path)
                .into_iter()
                .map(|app| {
                    let label = if app.default { format!("{}  ({})", app.name, t.files_open_default) } else { app.name.clone() };
                    Entry::item_owned(label, tree(TreeAction::Launch(p.clone(), Some(app))))
                })
                .collect();
            with.push(Entry::Separator);
            with.push(Entry::item_owned(t.files_open_other.to_owned(), tree(TreeAction::Launch(p.clone(), None))));
            entries.push(Entry::Sub { label: t.files_open_with.to_owned(), entries: with });
            entries.push(Entry::item_owned(t.files_edit.to_owned(), tree(TreeAction::Edit(p.clone()))));
        }
        if searched && !several {
            entries.push(Entry::item_owned(t.tree_show_in_tree.to_owned(), tree(TreeAction::ShowInTree(p.clone()))));
        }
        // As in the file manager of a terminal.
        let op = |o: TreeOp| tree(TreeAction::Op(o));
        entries.push(Entry::Separator);
        entries.push(Entry::item_owned(t.files_move.to_owned(), op(TreeOp::Move(targets.clone()))));
        entries.push(Entry::item_owned(t.duplicate.to_owned(), op(TreeOp::Duplicate(targets.clone()))));
        entries.push(Entry::item_owned(format!("📦  {}", t.files_compress), op(TreeOp::Compress(targets.clone()))));
        if targets.iter().all(|p| p.is_file() && p.file_name().is_some_and(|n| crate::files::is_zip(&n.to_string_lossy()))) {
            entries.push(Entry::item_owned(format!("📂  {}", t.files_extract), op(TreeOp::Extract(targets.clone()))));
        }
        // Windows has no such permissions.
        if cfg!(unix) {
            entries.push(Entry::item_owned(t.files_permissions.to_owned(), op(TreeOp::Permissions(targets.clone()))));
        }
        let dirs: Vec<PathBuf> = targets.iter().filter(|p| p.is_dir()).cloned().collect();
        if !dirs.is_empty() {
            entries.push(Entry::item_owned(format!("Σ  {}", t.files_dir_size), op(TreeOp::Sizes(dirs))));
        }
        entries.push(Entry::Separator);
        entries.push(Entry::item_owned(t.files_copy_path.to_owned(), tree(TreeAction::CopyPaths(targets.clone(), false))));
        entries.push(Entry::item_owned(t.tree_copy_relative.to_owned(), tree(TreeAction::CopyPaths(targets.clone(), true))));
        entries.push(Entry::item_owned(t.open_location.to_owned(), tree(TreeAction::Reveal(p.clone()))));
        entries.push(Entry::Separator);
        if !several {
            entries.push(Entry::item_owned(t.rename.to_owned(), tree(TreeAction::Rename(p.clone()))));
        }
        entries.push(Entry::item_owned(t.delete.to_owned(), tree(TreeAction::Delete(targets))));
        let _ = root;
        self.menu = Some(Menu::new(at, entries));
    }

    pub(super) fn tree_action(&mut self, action: TreeAction, window: &mut Window, cx: &mut Context<Self>) {
        self.tree.error = None;
        let root = self.tree_root(cx);
        match action {
            TreeAction::Op(op) => {
                if self.tree.ops.is_none() {
                    let view = self.new_tree_files(&root.display().to_string(), window, cx);
                    self.tree.ops = Some(Box::new(view));
                }
                let t = self.config.settings.language.strings();
                if let Some(view) = self.tree.ops.as_mut() {
                    view.fm.tree_op(op, t);
                }
                self.tree.picked.clear();
            }
            TreeAction::Open(p) if p.is_dir() => {
                self.tree.expanded.insert(p.clone());
                self.tree.selected = Some(p);
            }
            TreeAction::Open(p) => {
                self.tree.selected = Some(p.clone());
                if crate::openwith::is_binary(&p) {
                    crate::openwith::open(&p);
                } else {
                    self.edit_local_file(&p, window, cx);
                }
            }
            TreeAction::Launch(p, Some(app)) => crate::openwith::open_with(&p, &app),
            TreeAction::Launch(p, None) => crate::openwith::choose(&p),
            TreeAction::Edit(p) => self.edit_local_file(&p, window, cx),
            TreeAction::Terminal(p) => {
                self.new_tab_in(Some(p), cx);
                self.panel = Panel::Tabs;
                self.focus_pane(window, cx);
            }
            TreeAction::SearchIn(dir) => {
                self.tree.scope = dir.filter(|d| *d != root);
                self.tree.search = None;
                if self.tree.scope.is_some() {
                    let field = self.tree_query_field(window, cx);
                    window.focus(&field.read(cx).focus.clone());
                }
            }
            TreeAction::SetRoot(p) => self.set_tree_root(p),
            TreeAction::PickRoot => {
                let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(paths))) = picked.await else { return };
                    let Some(dir) = paths.into_iter().next() else { return };
                    let _ = this.update(cx, |this, cx| {
                        this.set_tree_root(Some(dir));
                        cx.notify();
                    });
                })
                .detach();
            }
            TreeAction::RootFromTerminal => {
                let dir = self.terminal_dir(cx);
                if dir.is_some() {
                    self.set_tree_root(dir);
                }
            }
            TreeAction::New(dir, kind) => {
                if dir != root {
                    self.tree.expanded.insert(dir.clone());
                }
                self.clear_tree_query(cx);
                self.start_naming(kind, dir, String::new(), window, cx);
            }
            TreeAction::Rename(p) => {
                let text = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.clear_tree_query(cx);
                self.tree.show(&root, &p);
                self.start_naming(NamingKind::Rename, p, text, window, cx);
            }
            TreeAction::ShowInTree(p) => {
                self.clear_tree_query(cx);
                if p.is_dir() {
                    self.tree.expanded.insert(p.clone());
                }
                self.tree.show(&root, &p);
            }
            TreeAction::CopyPaths(paths, relative) => {
                let text: Vec<String> = paths.iter().map(|p| if relative { p.strip_prefix(&root).unwrap_or(p) } else { p }.display().to_string()).collect();
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.join("\n")));
            }
            TreeAction::Reveal(p) => crate::config::reveal(&p),
            TreeAction::Delete(paths) => self.confirm = Some(super::overlays::Confirm::DeleteFiles(paths)),
            TreeAction::Refresh => {
                self.tree.listings.clear();
                self.tree.search = None;
            }
            TreeAction::CollapseAll => self.tree.expanded.clear(),
        }
        cx.notify();
    }

    fn clear_tree_query(&mut self, cx: &mut Context<Self>) {
        if let Some(f) = &self.tree.query {
            f.update(cx, |f, cx| f.set_text("", cx));
        }
        self.tree.search = None;
    }

    fn set_tree_root(&mut self, dir: Option<PathBuf>) {
        // The tab's folder (saved with its profile).
        if let Some(tab) = self.tabs.get_mut(self.active).filter(|t| t.ssh.is_none() && t.db.is_none()) {
            tab.root = Some(dir.unwrap_or_else(home_dir));
            self.tree.search = None;
            self.tree.selected = None;
            return;
        }
        self.config.settings.files_root = dir.filter(|d| *d != home_dir()).map(|d| d.display().to_string());
        self.tree.scope = None;
        self.tree.expanded.clear();
        self.tree.listings.clear();
        self.tree.search = None;
        self.tree.selected = None;
    }

    /// A name to type in place: Enter (or a click elsewhere) makes it, Escape gives up.
    fn start_naming(&mut self, kind: NamingKind, path: PathBuf, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let stem = match text.rfind('.') {
            Some(dot) if dot > 0 && kind == NamingKind::Rename => dot,
            _ => text.len(),
        };
        let field = cx.new(|cx| {
            let mut f = Field::new("", cx);
            f.set_text(text, cx);
            // The name without its extension selected, as in the Finder.
            f.select_range(0..stem);
            f
        });
        let sub = cx.subscribe_in(&field, window, |this, _, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Submit { .. } => {
                this.finish_naming(window, cx);
                cx.notify();
            }
            FieldEvent::Cancel => {
                this.tree.naming = None;
                cx.notify();
            }
            _ => {}
        });
        let focus = field.read(cx).focus.clone();
        window.focus(&focus);
        // A click elsewhere makes it too.
        let blur = cx.on_blur(&focus, window, |this, window, cx| {
            if this.tree.naming.is_some() {
                this.finish_naming(window, cx);
                cx.notify();
            }
        });
        blur.detach();
        self.tree.naming = Some(Naming { kind, path, field, _sub: sub });
    }

    /// Makes the file or folder named, or renames the item.
    fn finish_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(naming) = self.tree.naming.take() else { return };
        let text = naming.field.read(cx).text().to_owned();
        let name = text.trim();
        if name.is_empty() || name.contains('/') || (cfg!(windows) && name.contains('\\')) {
            return;
        }
        let t = self.config.settings.language.strings();
        let target = match naming.kind {
            NamingKind::Rename => naming.path.parent().map(|p| p.join(name)).unwrap_or_else(|| PathBuf::from(name)),
            _ => naming.path.join(name),
        };
        if target == naming.path {
            return;
        }
        if target.symlink_metadata().is_ok() {
            self.tree.error = Some(t.tree_exists.replace("{name}", name));
            return;
        }
        let result = match naming.kind {
            NamingKind::NewFile => std::fs::OpenOptions::new().write(true).create_new(true).open(&target).map(drop),
            NamingKind::NewFolder => std::fs::create_dir(&target),
            NamingKind::Rename => std::fs::rename(&naming.path, &target),
        };
        if let Err(e) = result {
            self.tree.error = Some(format!("{} : {e}", target.display()));
            return;
        }
        self.tree.listings.clear();
        let root = self.tree_root(cx);
        if naming.kind == NamingKind::Rename && self.tree.expanded.remove(&naming.path) {
            self.tree.expanded.insert(target.clone());
        }
        self.tree.show(&root, &target);
        if naming.kind == NamingKind::NewFile {
            self.edit_local_file(&target, window, cx);
        }
    }

    /// The files confirmed deleted: folders with all they hold.
    pub(super) fn delete_files(&mut self, paths: &[PathBuf]) {
        for p in paths {
            let result = if p.is_dir() && !p.is_symlink() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
            if let Err(e) = result {
                self.tree.error = Some(format!("{} : {e}", p.display()));
            }
            self.tree.picked.remove(p);
            if self.tree.selected.as_deref() == Some(p.as_path()) {
                self.tree.selected = None;
            }
        }
        self.tree.listings.clear();
        self.tree.search = None;
    }

    /// The tree's file manager: its work in the background, its errors, the folders it changed listed
    /// again. Every turn, wherever the island is.
    pub(super) fn poll_tree_ops(&mut self, t: &'static crate::i18n::Strings) {
        let Some(view) = self.tree.ops.as_mut() else { return };
        view.fm.poll(t);
        if let Some(e) = view.fm.take_error() {
            self.tree.error = Some(e);
        }
        if view.fm.readings != self.tree.ops_readings {
            self.tree.ops_readings = view.fm.readings;
            self.tree.listings.clear();
            self.tree.search = None;
        }
    }

    /// The dialog of what the tree asked for (where to move, permissions, names taken...), over the window.
    pub(super) fn tree_dialog_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.tree.ops.as_ref().is_some_and(|v| v.fm.dialog.is_some()) {
            return None;
        }
        let g = cx.global::<crate::ui::Look>().glass.clone();
        let t = self.config.settings.language.strings();
        self.dialog_field(window, cx);
        let dialog = self.files_dialog(true, &g, t, cx)?;
        Some(div().occlude().absolute().top_0().left_0().size_full().child(dialog).into_any_element())
    }

    /// Items of the tree (or from the Finder) dropped into `dir`: moved, or copied (from the Finder, or
    /// with ⌥).
    fn tree_drop(&mut self, paths: Vec<PathBuf>, dir: PathBuf, copy: bool, from_tree: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.tree.spring = None;
        // Items of the tree: not into themselves, nor where they already are.
        if paths.is_empty() || (from_tree && paths.iter().any(|p| dir.starts_with(p) || p.parent() == Some(dir.as_path()))) {
            return;
        }
        let op = if copy { TreeOp::CopyInto(paths, dir) } else { TreeOp::MoveInto(paths, dir) };
        self.tree_action(TreeAction::Op(op), window, cx);
    }

    /// Something dragged over row `path` (a folder still closed: `closed`): held there, the folder opens.
    fn tree_spring(&mut self, path: &Path, closed: bool, cx: &mut Context<Self>) {
        if !closed {
            self.tree.spring = None;
            return;
        }
        if self.tree.spring.as_ref().is_some_and(|(p, _)| p == path) {
            return;
        }
        self.tree.spring = Some((path.to_path_buf(), Instant::now()));
        let path = path.to_path_buf();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SPRING).await;
            let _ = this.update(cx, |this, cx| {
                let held = this.tree.spring.as_ref().is_some_and(|(p, since)| *p == path && since.elapsed() >= SPRING);
                if held && cx.has_active_drag() {
                    this.tree.expanded.insert(path.clone());
                    this.tree.listings.remove(&path);
                    this.tree.spring = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Items of the tree dragged out of the window: to the Finder or another app.
    fn tree_drag_out(&mut self, drag: &TreeDrag, position: gpui::Point<gpui::Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let vp = window.viewport_size();
        let (x, y) = (f32::from(position.x), f32::from(position.y));
        if x > 2. && y > 2. && x < f32::from(vp.width) - 2. && y < f32::from(vp.height) - 2. {
            return;
        }
        if crate::dragout::button_down() {
            cx.stop_active_drag(window);
            self.tree.spring = None;
            crate::dragout::start_files(&drag.0);
        }
    }

    /// Opens a text file of this computer in the editor, beside the terminals of the local tab shown.
    pub(super) fn edit_local_file(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.open_doc(path, window, cx);
    }

    /// Something changed on disk: the folders are listed again.
    pub(super) fn tree_changed(&mut self) {
        self.tree.listings.clear();
    }

    /// The switch under Local: the tabs, the files, git.
    pub(super) fn panel_switch(&self, g: &Glass, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.config.settings.language.strings();
        let seg = |id: &'static str, glyph: &'static str, label: &'static str, panel: Panel| {
            let on = self.panel == panel;
            // The one shown named; the others, their icon (named on hover).
            div()
                .id(id)
                .when(on, |d| d.flex_1().px(px(10.)))
                .when(!on, |d| d.w(px(36.)).flex_none().tooltip(tooltip(label)))
                .h(px(26.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .when(on, |d| d.bg(g.picked).text_color(g.text))
                .when(!on, |d| d.text_color(g.muted).hover(|s| s.bg(g.hover).text_color(g.text)))
                .gap(px(5.))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.panel = panel;
                    cx.notify();
                }))
                .child(crate::ui::icons::icon(glyph, 14., if on { g.accent } else { g.muted }))
                .when(on, |d| d.child(label))
        };
        div()
            .flex()
            .gap(px(4.))
            .child(seg("panel-tabs", "list", t.cat_local, Panel::Tabs))
            .child(seg("panel-files", "folder", t.cat_files, Panel::Files))
            .child(seg("panel-git", "git-branch", t.ws_git, Panel::Git))
            .child(seg("panel-db", "database", "BDD", Panel::Bases))
    }
}

fn tree_button(g: &Glass, id: &'static str, glyph: &'static str) -> gpui::Stateful<gpui::Div> {
    div().id(id).group(id).size(px(24.)).flex_none().rounded(px(7.)).flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(g.hover)).child(crate::ui::icons::icon(glyph, 14., g.muted).group_hover(id, |s| s.text_color(g.text)))
}

/// A tooltip with `text`.
pub(super) fn tooltip(text: impl Into<gpui::SharedString>) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
    let text: gpui::SharedString = text.into();
    move |_, cx| cx.new(|_| super::panebar::Tip(text.clone())).into()
}
