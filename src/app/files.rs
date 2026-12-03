//! The file manager of an SSH tab, FileZilla style: this computer on the left, the server on the right,
//! transfers by drag and drop or buttons, a queue with progress at the bottom, and rename / delete /
//! new folder / permissions on either side.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use super::*;
use super::editor::{Editor, EditorAction};
use super::filesearch::{Hit, Search, State as SearchState};
use super::imageview::{viewable, ImageAction, ImageView};
use super::perms::{perm_ui, PermEdit};
use super::viewer::{Viewer, ViewerAction};
use crate::sftp::{self, Entry, Event, Request};

/// How making an archive ended.
type ZipResult = Result<(), String>;

/// Where a panel's files are.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Side {
    Local,
    Remote,
}

#[derive(Clone, Copy, PartialEq)]
enum SortBy {
    Name,
    Size,
    Modified,
    Mode,
}

/// Rows being dragged from a panel.
#[derive(Clone)]
struct FilesDrag {
    from: Side,
    names: Vec<String>,
}

struct Panel {
    /// Current directory (a local path, or an absolute remote path).
    path: String,
    /// The path field, as typed.
    path_text: String,
    entries: Vec<Entry>,
    selected: HashSet<String>,
    /// Last clicked row, for Shift+click ranges.
    anchor: Option<String>,
    /// A selection rectangle being drawn: the row it started on (the number of rows: below them) and
    /// where on screen.
    marquee: Option<(usize, Pos2)>,
    sort: (SortBy, bool),
    loading: bool,
    /// Indexes of `entries` in display order, and what it was computed for: rebuilt only when the
    /// entries, the sort or the hidden files setting change (big folders would re-sort every frame).
    order: Vec<usize>,
    order_for: Option<(u64, SortBy, bool, bool)>,
    /// Bumped whenever `entries` is replaced.
    generation: u64,
    /// Path completion: the suggestion picked with the arrows (and whether the arrows were used).
    completion: (usize, bool),
    /// Items just moved or sent into a folder (its path, their names): selected there once listed, to
    /// be seen at a glance.
    arrived: Option<(String, HashSet<String>)>,
    /// The search under this folder, shown in place of the listing while open.
    search: Option<Box<Search>>,
}

impl Panel {
    fn new(path: String) -> Self {
        Self { path_text: path.clone(), path, entries: Vec::new(), selected: HashSet::new(), anchor: None, marquee: None, sort: (SortBy::Name, true), loading: false, order: Vec::new(), order_for: None, generation: 0, completion: (0, false), arrived: None, search: None }
    }

    fn set_entries(&mut self, entries: Vec<Entry>) {
        self.entries = entries;
        self.generation += 1;
        let names: HashSet<&str> = self.entries.iter().map(|e| e.name.as_str()).collect();
        self.selected.retain(|n| names.contains(n.as_str()));
        if let Some((dir, arrived)) = &mut self.arrived
            && *dir == self.path
        {
            // Those not there yet (a transfer running) are selected when they are.
            let (there, later): (HashSet<String>, HashSet<String>) = arrived.drain().partition(|n| names.contains(n.as_str()));
            *arrived = later;
            self.selected.extend(there);
            if arrived.is_empty() {
                self.arrived = None;
            }
        }
    }

    /// Marks `names`, sent into folder `dir`, to be selected there.
    fn arriving(&mut self, dir: &str, names: impl IntoIterator<Item = String>) {
        self.arrived = Some((dir.to_owned(), names.into_iter().collect()));
    }

    /// Display order: directories first, then the chosen column; hidden files filtered.
    fn ensure_order(&mut self, show_hidden: bool) {
        let key = (self.generation, self.sort.0, self.sort.1, show_hidden);
        if self.order_for == Some(key) {
            return;
        }
        let lower: Vec<String> = self.entries.iter().map(|e| e.name.to_lowercase()).collect();
        let mut order: Vec<usize> = (0..self.entries.len()).filter(|&i| show_hidden || !self.entries[i].name.starts_with('.')).collect();
        let (by, asc) = self.sort;
        order.sort_by(|&a, &b| {
            let (x, y) = (&self.entries[a], &self.entries[b]);
            let o = match by {
                SortBy::Name => lower[a].cmp(&lower[b]),
                SortBy::Size => x.size.cmp(&y.size),
                SortBy::Modified => x.mtime.cmp(&y.mtime),
                SortBy::Mode => x.mode.cmp(&y.mode),
            };
            y.is_dir.cmp(&x.is_dir).then(if asc { o } else { o.reverse() })
        });
        self.order = order;
        self.order_for = Some(key);
    }

    /// Names in display order.
    fn ordered_names(&self) -> Vec<String> {
        self.order.iter().map(|&i| self.entries[i].name.clone()).collect()
    }

    fn selection(&self) -> Vec<String> {
        let mut names: Vec<String> = self.selected.iter().cloned().collect();
        names.sort();
        names
    }
}

#[derive(Clone, PartialEq)]
enum TransferState {
    Queued,
    Running,
    /// Done; how many files were skipped because they already existed.
    Done(u64),
    Failed(String),
}

/// What a line of the queue does.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Download,
    Upload,
    /// A zip archive being made (no progress, no cancel).
    Zip,
    /// A zip archive being extracted (no progress, no cancel).
    Unzip,
    Delete,
    Move,
    Copy,
    Chmod,
}

impl Kind {
    fn icon(self) -> &'static str {
        match self {
            Kind::Download => "↓",
            Kind::Upload => "↑",
            Kind::Zip => "📦",
            Kind::Unzip => "📂",
            Kind::Delete => "🗑",
            Kind::Move => "➡",
            Kind::Copy => "⧉",
            Kind::Chmod => "🔒",
        }
    }

    /// Counted in items rather than bytes.
    fn items(self) -> bool {
        matches!(self, Kind::Delete | Kind::Move | Kind::Chmod)
    }
}

/// How long a change goes on before it gets a line in the queue (the quick ones stay out of it).
const SHOW_AFTER: std::time::Duration = std::time::Duration::from_millis(400);

/// Printed by the scripts run on the server before anything else (see `run_on_server`).
const SHELL_MARK: &str = "RONNIE_SH";
/// The result of a script the server didn't run: it has no shell for this account.
const NO_SHELL: &str = "\u{0}no shell";

struct Transfer {
    id: u64,
    kind: Kind,
    label: String,
    done: u64,
    total: u64,
    current: String,
    state: TransferState,
    started: Instant,
    /// The recent speed (bytes per second, smoothed), and where it was last measured.
    rate: f64,
    sample: Option<(Instant, u64)>,
    /// How long it took, once done.
    took: Option<std::time::Duration>,
}

impl Transfer {
    fn new(id: u64, kind: Kind, label: String, state: TransferState) -> Self {
        Transfer { id, kind, label, done: 0, total: 0, current: String::new(), state, started: Instant::now(), rate: 0.0, sample: None, took: None }
    }
}

/// A dialog of the file manager.
enum Dialog {
    Rename { side: Side, from: String, text: String, fresh: bool },
    Mkdir { side: Side, text: String, fresh: bool },
    NewFile { side: Side, text: String, fresh: bool },
    Delete { side: Side, names: Vec<String> },
    /// Items (their paths) to move into a folder picked by browsing from `dir`; `text`: the path typed.
    /// `copy`: copied there instead.
    Move { side: Side, from: Vec<String>, dir: String, text: String, copy: bool },
    Chmod { side: Side, edit: Box<PermEdit> },
    /// Some of the files to transfer already exist on the other side.
    Conflict { from: Side, names: Vec<String>, target: String, existing: Vec<String> },
    /// Some of the items moved into folder `dir` (a path) already exist there; `from`: their paths.
    MoveConflict { side: Side, from: Vec<String>, dir: String, existing: Vec<String> },
    /// Some of the items copied (`pairs`: from, to) already exist where they go.
    CopyConflict { side: Side, pairs: Vec<(String, String)>, existing: Vec<String> },
    /// Files dragged from the Finder onto a folder where some names exist.
    ImportConflict { side: Side, paths: Vec<std::path::PathBuf>, dir: String, existing: Vec<String> },
    /// A remote item dragged out (promised) onto a folder where its name exists.
    PromiseConflict(PromiseAsk),
}

/// A promised item to download: its remote path, the folder it was dropped in, who waits for it.
struct PromiseAsk {
    path: String,
    dir: std::path::PathBuf,
    done: std::sync::mpsc::Sender<Result<(), String>>,
}

impl PromiseAsk {
    fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// The answer to "already exists" kept for the rest of the session, when asked to: 0 none, 1 replace,
/// 2 skip. Shared by every file manager.
static CONFLICT_CHOICE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Replace (true) or skip (false), if chosen for the session.
fn session_choice() -> Option<bool> {
    match CONFLICT_CHOICE.load(std::sync::atomic::Ordering::Relaxed) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// The size of the files under `root` on this computer (links not followed).
fn local_dir_size(root: &std::path::Path) -> std::io::Result<u64> {
    let mut total = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let Ok(meta) = entry.path().symlink_metadata() else { continue };
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                total += meta.len();
            }
        }
    }
    Ok(total)
}

/// Moves `from` to `to` on this computer: renamed if `to` is free; folders merged; a file there replaced
/// if `overwrite`. How many items stayed (not replaced).
fn move_local(from: &std::path::Path, to: &std::path::Path, overwrite: bool) -> std::io::Result<u64> {
    let Ok(target) = std::fs::symlink_metadata(to) else {
        std::fs::rename(from, to)?;
        return Ok(0);
    };
    let source = std::fs::symlink_metadata(from)?;
    if source.is_dir() && target.is_dir() {
        let mut kept = 0;
        for child in std::fs::read_dir(from)?.flatten() {
            kept += move_local(&child.path(), &to.join(child.file_name()), overwrite)?;
        }
        if kept == 0 {
            let _ = std::fs::remove_dir(from);
        }
        return Ok(kept);
    }
    if !overwrite {
        return Ok(1);
    }
    if target.is_dir() {
        std::fs::remove_dir_all(to)?;
    } else {
        std::fs::remove_file(to)?;
    }
    std::fs::rename(from, to)?;
    Ok(0)
}

enum Status {
    Connecting,
    Ready,
    Closed(String),
}

/// Which program to open a file with.
#[derive(Clone)]
pub(super) enum OpenWith {
    Default,
    App(crate::openwith::App),
    /// Asked to the user.
    Choose,
}

impl OpenWith {
    pub(super) fn launch(&self, path: &std::path::Path) {
        match self {
            OpenWith::Default => crate::openwith::open(path),
            OpenWith::App(app) => crate::openwith::open_with(path, app),
            OpenWith::Choose => crate::openwith::choose(path),
        }
    }
}

/// What the sidebar's file tree has done by a file manager of this computer, as from its local panel
/// (the same dialogs, questions about names taken, archives). The items of one are in the same folder.
pub(super) enum TreeOp {
    /// Asks where to.
    Move(Vec<std::path::PathBuf>),
    /// Dropped onto a folder: moved, or copied (from elsewhere, or with ⌥).
    MoveInto(Vec<std::path::PathBuf>, std::path::PathBuf),
    CopyInto(Vec<std::path::PathBuf>, std::path::PathBuf),
    Duplicate(Vec<std::path::PathBuf>),
    Compress(Vec<std::path::PathBuf>),
    Extract(Vec<std::path::PathBuf>),
    Permissions(Vec<std::path::PathBuf>),
    Sizes(Vec<std::path::PathBuf>),
    Delete(Vec<std::path::PathBuf>),
}

/// What the file manager asks its tab to do.
pub(super) enum FilesAction {
    None,
    ShowTerminal,
    Reconnect,
}

pub(super) struct FileManager {
    /// The SSH host; None: a local terminal's file manager (this computer only, one panel).
    pub host: Option<Uuid>,
    /// "name · user@address", shown while connecting.
    host_label: Option<String>,
    conn: Option<sftp::Connection>,
    status: Status,
    local: Panel,
    remote: Panel,
    transfers: Vec<Transfer>,
    next_id: u64,
    dialog: Option<Dialog>,
    /// "Always, for this session" ticked in the conflict dialog.
    remember_choice: bool,
    /// Sizes of folders asked for (by side and path): None while counting, then the total.
    dir_sizes: HashMap<(Side, String), Option<Result<u64, String>>>,
    /// Folders of this computer being counted.
    local_sizing: Vec<(String, std::sync::mpsc::Receiver<Result<u64, String>>)>,
    /// Folders of the server being counted with its `find`: an Err goes on through SFTP (much slower).
    remote_sizing: Vec<(String, std::sync::mpsc::Receiver<Result<u64, String>>)>,
    error: Option<String>,
    show_hidden: bool,
    /// The panel the keyboard acts on (last clicked).
    active: Side,
    /// The remote home directory, known once connected.
    home: Option<String>,
    /// The terminal's directory when last followed: the file manager goes there again only once the
    /// terminal has moved, not to undo the user's browsing.
    terminal_dir: Option<String>,
    /// A terminal directory under `~`, waiting for the home directory to be known.
    pending_dir: Option<String>,
    /// A file being edited, shown in place of the panels.
    pub editor: Option<Box<Editor>>,
    /// A file too big to edit, shown read-only.
    pub viewer: Option<Box<Viewer>>,
    /// Images of a folder previewed, shown in place of the panels.
    pub image: Option<Box<ImageView>>,
    /// The host, for commands run on the server (compressing), and what wakes the window up.
    ssh_host: Option<SshHost>,
    ctx: Option<egui::Context>,
    askpass: Option<crate::askpass::Server>,
    /// Folder names for path completion, by side and folder (remote ones asked for in the background).
    dir_cache: HashMap<(bool, String), (Instant, Vec<(String, bool)>)>,
    completion_pending: HashSet<String>,
    /// Work on another thread (archives, local copies and deletions): its line in the queue, and the
    /// result to come.
    jobs: Vec<(u64, Side, std::sync::mpsc::Receiver<ZipResult>)>,
    /// Changes going on whose line isn't shown yet (see SHOW_AFTER).
    pending: Vec<Transfer>,
    /// What to ask the SFTP session for instead, if the server runs no commands (by job).
    fallbacks: HashMap<u64, Request>,
    /// The local panel's share of the width, moved by dragging the line between the panels.
    split: f32,
    /// The queue's height once dragged.
    queue_h: Option<f32>,
    /// Remote items dragged out as promises (macOS): their paths, and where the system wants them.
    promised: Vec<(Vec<String>, std::sync::mpsc::Receiver<crate::dragout::Ask>)>,
    /// Downloads of promised items, by transfer: told when over.
    promise_done: HashMap<u64, std::sync::mpsc::Sender<Result<(), String>>>,
    /// Promised items waiting their turn (one asked about at a time, when its name is taken).
    promise_queue: std::collections::VecDeque<PromiseAsk>,
    /// Promised items downloaded aside to be kept beside the existing one: where they go once there.
    promise_moves: HashMap<u64, (std::path::PathBuf, std::path::PathBuf)>,
    /// Remote items being downloaded to a temporary folder, dragged out from there once they are (the
    /// transfer, and the files to drag).
    preparing: Option<(u64, Vec<std::path::PathBuf>)>,
    /// Remote files being downloaded to a temporary folder, to open with a program once there.
    opening: Vec<(u64, std::path::PathBuf, OpenWith)>,
    /// Counts the local folder's readings: what shows these files elsewhere (the sidebar's tree) reads
    /// them again when it changes.
    pub(super) readings: u64,
}

impl FileManager {
    /// Starts in the host's last folders (or the home directories).
    pub fn new(host: &SshHost) -> Self {
        let home = directories::BaseDirs::new().map(|d| d.home_dir().display().to_string()).unwrap_or_else(|| "/".into());
        let local = host.sftp_local.as_ref().filter(|p| std::path::Path::new(p).is_dir()).cloned().unwrap_or(home);
        let mut fm = Self {
            host: Some(host.id),
            host_label: Some(format!("{}  ·  {}", host.name, host.address())),
            conn: None,
            status: Status::Connecting,
            local: Panel::new(local),
            remote: Panel::new(host.sftp_remote.clone().unwrap_or_default()),
            transfers: Vec::new(),
            next_id: 1,
            dialog: None,
            remember_choice: false,
            dir_sizes: HashMap::new(),
            local_sizing: Vec::new(),
            remote_sizing: Vec::new(),
            error: None,
            show_hidden: false,
            active: Side::Remote,
            home: None,
            terminal_dir: None,
            pending_dir: None,
            editor: None,
            viewer: None,
            image: None,
            ssh_host: None,
            ctx: None,
            askpass: None,
            jobs: Vec::new(),
            pending: Vec::new(),
            fallbacks: HashMap::new(),
            dir_cache: HashMap::new(),
            completion_pending: HashSet::new(),
            split: 0.5,
            queue_h: None,
            promised: Vec::new(),
            promise_done: HashMap::new(),
            promise_queue: std::collections::VecDeque::new(),
            promise_moves: HashMap::new(),
            preparing: None,
            opening: Vec::new(),
            readings: 0,
        };
        fm.read_local();
        fm
    }

    /// This computer's files only (a local terminal tab), starting in `dir`.
    pub fn local(dir: &str) -> Self {
        let mut fm = Self::new(&SshHost::new());
        fm.host = None;
        fm.host_label = None;
        fm.local = Panel::new(dir.to_owned());
        fm.active = Side::Local;
        fm.terminal_dir = Some(dir.to_owned());
        fm.read_local();
        fm
    }

    /// The sidebar tree's file manager, never shown (see `TreeOp`).
    pub(super) fn for_tree(dir: &str, ctx: &egui::Context) -> Self {
        let mut fm = Self::local(dir);
        fm.ctx = Some(ctx.clone());
        fm
    }

    /// A local terminal moved to another folder: go there too (only when it moved, not to undo browsing).
    pub fn follow_local(&mut self, dir: Option<String>) {
        let Some(dir) = dir.filter(|d| self.terminal_dir.as_ref() != Some(d) && std::path::Path::new(d).is_dir()) else { return };
        self.terminal_dir = Some(dir.clone());
        if self.editor.is_none() && self.viewer.is_none() && self.image.is_none() {
            self.open_dir(Side::Local, dir);
        }
    }

    /// Opens the SFTP session; ssh's questions (password, host key) go to the askpass prompter.
    pub fn connect(&mut self, ctx: &egui::Context, host: &SshHost, askpass: &crate::askpass::Server) {
        self.ssh_host = Some(host.clone());
        self.ctx = Some(ctx.clone());
        self.askpass = Some(askpass.clone());
        let launch = host.sftp_command();
        match sftp::Connection::open(&crate::waker::Waker::from(ctx), &launch.program, &launch.args, &launch.env) {
            Ok(conn) => {
                if let Some(pid) = conn.pid {
                    askpass.allow_interactive(pid, host);
                }
                self.conn = Some(conn);
                self.status = Status::Connecting;
                self.error = None;
            }
            Err(e) => self.status = Status::Closed(format!("{e:#}")),
        }
    }

    /// Opens the terminal's working directory on the server (it may start with `~`), when it changed
    /// since last time.
    pub fn follow_terminal(&mut self, dir: Option<String>) {
        let Some(dir) = dir.filter(|d| self.terminal_dir.as_ref() != Some(d)) else { return };
        self.terminal_dir = Some(dir.clone());
        match self.resolve_home(&dir) {
            Some(path) if matches!(self.status, Status::Ready) => self.open_dir(Side::Remote, path),
            // Listed once connected.
            Some(path) => self.remote.path = path,
            None => self.pending_dir = Some(dir),
        }
    }

    /// `dir` with a leading `~` replaced by the home directory (None while it is unknown).
    fn resolve_home(&self, dir: &str) -> Option<String> {
        match dir.strip_prefix('~') {
            Some("") => self.home.clone(),
            Some(rest) if rest.starts_with('/') => self.home.as_deref().map(|h| sftp::join(h, rest.trim_start_matches('/'))),
            _ => Some(dir.to_owned()),
        }
    }

    /// Does what the sidebar's tree asks (see `TreeOp`).
    pub(super) fn tree_op(&mut self, op: TreeOp, t: &Strings) {
        self.error = None;
        // The local panel in the items' folder, for what works on names there.
        let names_in = |fm: &mut Self, paths: &[std::path::PathBuf]| -> Vec<String> {
            if let Some(dir) = paths.first().and_then(|p| p.parent()) {
                fm.open_dir(Side::Local, dir.display().to_string());
            }
            paths.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect()
        };
        let text = |paths: &[std::path::PathBuf]| paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>();
        match op {
            TreeOp::Move(paths) => {
                let dir = paths.first().and_then(|p| p.parent()).map(|d| d.display().to_string()).unwrap_or_default();
                self.dialog = Some(Dialog::Move { side: Side::Local, from: text(&paths), text: dir.clone(), dir, copy: false });
            }
            TreeOp::MoveInto(paths, dir) => {
                names_in(self, &paths);
                self.move_paths(Side::Local, text(&paths), &dir.display().to_string());
            }
            TreeOp::CopyInto(paths, dir) => self.import(Side::Local, paths, dir.display().to_string(), t),
            TreeOp::Duplicate(paths) => {
                let names = names_in(self, &paths);
                self.duplicate(Side::Local, &names, t);
            }
            TreeOp::Compress(paths) => {
                let names = names_in(self, &paths);
                self.compress(Side::Local, names, t);
            }
            TreeOp::Extract(paths) => {
                let names = names_in(self, &paths);
                self.extract(Side::Local, names, t);
            }
            TreeOp::Permissions(paths) => {
                let names = names_in(self, &paths);
                let chosen: Vec<&Entry> = self.local.entries.iter().filter(|e| names.contains(&e.name)).collect();
                let modes: Vec<Option<u32>> = chosen.iter().map(|e| e.mode).collect();
                let any_dir = chosen.iter().any(|e| e.is_dir);
                self.dialog = Some(Dialog::Chmod { side: Side::Local, edit: Box::new(PermEdit::new(names, &modes, any_dir, None)) });
            }
            TreeOp::Sizes(paths) => {
                let names = names_in(self, &paths);
                let ctx = self.ctx.clone();
                self.count_sizes(Side::Local, &names, ctx);
            }
            TreeOp::Delete(paths) => {
                let names = names_in(self, &paths);
                self.dialog = Some(Dialog::Delete { side: Side::Local, names });
            }
        }
    }

    /// The dialogs of what the tree asked for.
    pub(super) fn tree_dialogs(&mut self, ctx: &egui::Context, theme: &Theme, t: &Strings) {
        self.dialog_ui(ctx, theme, t);
    }

    /// The size counted of a local folder: None while counting.
    pub(super) fn local_size(&self, path: &std::path::Path) -> Option<&Option<Result<u64, String>>> {
        self.dir_sizes.get(&(Side::Local, path.display().to_string()))
    }

    /// Archives being made, or copies.
    pub(super) fn working(&self) -> bool {
        !self.jobs.is_empty()
    }

    pub(super) fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }

    /// Opens `name` of `side` in the editor (an image in the preview).
    fn edit(&mut self, side: Side, name: &str, t: &Strings) {
        if viewable(name) {
            self.preview(side, name);
            return;
        }
        let path = self.path_of(side, name);
        // A document of another program (Excel, Word, PDF...): opened with it, as the system would.
        if side == Side::Local && crate::openwith::is_binary(std::path::Path::new(&path)) {
            crate::openwith::open(std::path::Path::new(&path));
            return;
        }
        let size = self.panel(side).entries.iter().find(|e| e.name == name).map_or(0, |e| e.size);
        if size > sftp::MAX_EDIT {
            self.view(side, name);
            return;
        }
        let mut editor = Box::new(Editor::opening(side == Side::Remote, path.clone(), name.to_owned()));
        match side {
            Side::Local => editor.loaded(read_local_file(&path, t), t),
            Side::Remote => self.send(Request::ReadFile(path)),
        }
        self.editor = Some(editor);
    }

    /// Folders completing what is typed in `side`'s path field: (the typed text up to its last
    /// separator, matching names). Nothing while the field shows the current folder.
    fn path_suggestions(&mut self, side: Side) -> (String, Vec<String>) {
        let panel = self.panel(side);
        let text = panel.path_text.clone();
        if text == panel.path || text.is_empty() {
            return (String::new(), Vec::new());
        }
        let seps: &[char] = if side == Side::Local && cfg!(windows) { &['/', '\\'] } else { &['/'] };
        let Some(sep) = text.rfind(seps) else { return (String::new(), Vec::new()) };
        let (head, prefix) = (text[..=sep].to_owned(), text[sep + 1..].to_owned());
        let dir = match side {
            Side::Local => match head.strip_prefix('~') {
                Some(rest) => directories::BaseDirs::new().map(|d| format!("{}{rest}", d.home_dir().display())).unwrap_or_else(|| head.clone()),
                None => head.clone(),
            },
            // Listings are asked without the trailing "/" (except the root).
            Side::Remote => if head.len() > 1 { head.trim_end_matches('/').to_owned() } else { head.clone() },
        };
        let key = (side == Side::Remote, dir.clone());
        let fresh = self.dir_cache.get(&key).is_some_and(|(at, _)| at.elapsed().as_secs() < 5);
        if !fresh {
            match side {
                Side::Local => {
                    let dirs = std::fs::read_dir(&dir).map(|d| d.flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path().is_dir())).collect()).unwrap_or_default();
                    self.dir_cache.insert(key.clone(), (Instant::now(), dirs));
                }
                Side::Remote if dir == self.remote.path => {
                    let dirs = self.remote.entries.iter().map(|e| (e.name.clone(), e.is_dir)).collect();
                    self.dir_cache.insert(key.clone(), (Instant::now(), dirs));
                }
                Side::Remote => {
                    if self.conn.is_some() && self.completion_pending.insert(dir.clone()) {
                        self.send(Request::List(dir.clone()));
                    }
                    if !self.dir_cache.contains_key(&key) {
                        return (head, Vec::new());
                    }
                }
            }
        }
        let lower = prefix.to_lowercase();
        let hidden = prefix.starts_with('.') || self.show_hidden;
        let mut names: Vec<String> = self.dir_cache[&key].1.iter().filter(|(n, is_dir)| *is_dir && (hidden || !n.starts_with('.')) && n.to_lowercase().starts_with(&lower) && sftp::valid_name(n)).map(|(n, _)| n.clone()).collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.truncate(8);
        (head, names)
    }

    /// The folders in `dir` of `side`, sorted (None while the server has not told).
    fn subfolders(&mut self, side: Side, dir: &str) -> Option<Vec<String>> {
        let entries = match side {
            Side::Local => {
                let key = (false, dir.to_owned());
                if !self.dir_cache.get(&key).is_some_and(|(at, _)| at.elapsed().as_secs() < 5) {
                    let entries = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path().is_dir())).collect()).unwrap_or_default();
                    self.dir_cache.insert(key.clone(), (Instant::now(), entries));
                }
                self.dir_cache[&key].1.clone()
            }
            Side::Remote => self.remote_entries(dir)?,
        };
        let mut names: Vec<String> = entries.into_iter().filter(|(n, is_dir)| *is_dir && (self.show_hidden || !n.starts_with('.'))).map(|(n, _)| n).collect();
        names.sort_by_key(|n| n.to_lowercase());
        Some(names)
    }

    /// The server's entries of `dir` (name, is a folder), for the terminal's path suggestions: from the
    /// cache, else asked for in the background (None until they arrive).
    pub fn remote_entries(&mut self, dir: &str) -> Option<Vec<(String, bool)>> {
        if !matches!(self.status, Status::Ready) {
            return None;
        }
        let dir = if dir.len() > 1 { dir.trim_end_matches('/').to_owned() } else { dir.to_owned() };
        // The folder the panel shows: already listed.
        if dir == self.remote.path && !self.remote.loading {
            return Some(self.remote.entries.iter().map(|e| (e.name.clone(), e.is_dir)).collect());
        }
        let key = (true, dir.clone());
        let fresh = self.dir_cache.get(&key).is_some_and(|(at, _)| at.elapsed().as_secs() < 5);
        if !fresh && self.completion_pending.insert(dir.clone()) {
            self.send(Request::List(dir));
        }
        self.dir_cache.get(&key).map(|(_, e)| e.clone())
    }

    /// The SFTP session is still opening.
    pub fn connecting(&self) -> bool {
        matches!(self.status, Status::Connecting)
    }

    /// The server's home directory, once connected.
    pub fn remote_home(&self) -> Option<&str> {
        self.home.as_deref()
    }

    /// Opens `name` of `side` in the read-only viewer (any size).
    fn view(&mut self, side: Side, name: &str) {
        let path = self.path_of(side, name);
        let size = match side {
            Side::Local => std::fs::metadata(&path).map_or(0, |m| m.len()),
            Side::Remote => self.panel(side).entries.iter().find(|e| e.name == name).map_or(0, |e| e.size),
        };
        self.viewer = Some(Box::new(Viewer::new(side == Side::Remote, path, name.to_owned(), size)));
    }

    /// Previews the image `name` of `side`, among the folder's other images (in the panel's order).
    fn preview(&mut self, side: Side, name: &str) {
        let show_hidden = self.show_hidden;
        let panel = self.panel(side);
        panel.ensure_order(show_hidden);
        let mut names: Vec<String> = panel.ordered_names().into_iter().filter(|n| viewable(n) && panel.entries.iter().any(|e| &e.name == n && !e.is_dir)).collect();
        if !names.iter().any(|n| n == name) {
            names = vec![name.to_owned()];
        }
        let index = names.iter().position(|n| n == name).unwrap_or(0);
        let dir = panel.path.clone();
        self.image = Some(Box::new(ImageView::new(side == Side::Remote, dir, names, index)));
    }

    /// Asks the server for the image previewed, when it wants one (a local one reads itself).
    fn feed_image(&mut self) {
        let (Some(view), Some(ctx)) = (&mut self.image, &self.ctx) else { return };
        let Some(path) = view.take_request(ctx) else { return };
        match &self.conn {
            Some(conn) => conn.send(Request::ReadFile(path)),
            None => view.arrived(ctx, &path, Err(String::new())),
        }
    }

    /// Gives the viewer the part of its file it needs next (one per frame, so that searching a big local
    /// file never freezes the window).
    fn feed_viewer(&mut self) {
        let Some(viewer) = &mut self.viewer else { return };
        let Some(req) = viewer.take_request() else { return };
        if viewer.remote {
            let path = viewer.path.clone();
            if let Some(conn) = &self.conn {
                conn.send(Request::ReadRange { path, offset: req.offset, len: req.len, tail: req.tail });
            } else {
                viewer.range_arrived(Err(String::new()));
            }
        } else {
            let result = read_local_range(&viewer.path, req.offset, req.len, req.tail);
            viewer.range_arrived(result);
        }
    }

    /// Does what the editor asked.
    fn editor_action(&mut self, action: EditorAction, t: &Strings) {
        let Some(editor) = &mut self.editor else { return };
        match action {
            EditorAction::None => {}
            EditorAction::Close => {
                self.editor = None;
                // Sizes and dates changed.
                self.read_local();
                self.list_remote();
            }
            EditorAction::Reload if editor.remote => {
                if self.conn.is_some() {
                    let path = editor.path.clone();
                    self.send(Request::ReadFile(path));
                } else {
                    editor.save_failed(t.editor_disconnected.to_owned());
                }
            }
            EditorAction::Reload => {
                let result = read_local_file(&editor.path, t);
                editor.loaded(result, t);
            }
            EditorAction::Save { data, mtime, force } if editor.remote => {
                if self.conn.is_some() && matches!(self.status, Status::Ready) {
                    let path = editor.path.clone();
                    self.send(Request::WriteFile { path, data, mtime, force });
                } else {
                    editor.save_failed(t.editor_disconnected.to_owned());
                }
            }
            EditorAction::Save { data, mtime, force } => save_local(editor, &data, mtime, force, t),
        }
    }

    /// Transfers not finished yet (to warn before closing).
    pub fn busy(&self) -> bool {
        !self.jobs.is_empty() || !self.pending.is_empty() || self.transfers.iter().any(|t| matches!(t.state, TransferState::Queued | TransferState::Running))
    }

    /// The folders to remember for the host: (local, remote).
    pub fn folders(&self) -> (String, Option<String>) {
        (self.local.path.clone(), (!self.remote.path.is_empty()).then(|| self.remote.path.clone()))
    }

    fn send(&self, request: Request) {
        if let Some(conn) = &self.conn {
            conn.send(request);
        }
    }

    fn list_remote(&mut self) {
        if !self.remote.path.is_empty() {
            self.remote.loading = true;
            self.send(Request::List(self.remote.path.clone()));
        }
    }

    fn read_local(&mut self) {
        self.readings += 1;
        let path = std::path::PathBuf::from(&self.local.path);
        match std::fs::read_dir(&path) {
            Ok(dir) => {
                self.local.set_entries(dir.flatten().filter_map(|e| local_entry(&e)).collect());
                self.local.path_text = self.local.path.clone();
            }
            Err(e) => self.error = Some(format!("{} : {e}", path.display())),
        }
    }

    /// Handles what the session sent. Called every frame, for every tab (transfers go on in the background).
    pub fn poll(&mut self, t: &Strings) {
        self.poll_jobs(t);
        self.show_pending();
        let mut counted = Vec::new();
        self.local_sizing.retain(|(path, rx)| match rx.try_recv() {
            Ok(result) => {
                counted.push((path.clone(), result));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        });
        for (path, result) in counted {
            self.dir_sizes.insert((Side::Local, path), Some(result));
        }
        let mut counted = Vec::new();
        self.remote_sizing.retain(|(path, rx)| match rx.try_recv() {
            Ok(result) => {
                counted.push((path.clone(), result));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                counted.push((path.clone(), Err(String::new())));
                false
            }
        });
        for (path, result) in counted {
            match result {
                Ok(n) => {
                    self.dir_sizes.insert((Side::Remote, path), Some(Ok(n)));
                }
                Err(_) => self.send(Request::DirSize(vec![path])),
            }
        }
        self.feed_viewer();
        self.feed_image();
        self.poll_drag_out();
        self.poll_opening();
        let Some(conn) = &self.conn else { return };
        for event in conn.poll() {
            match event {
                Event::Connected { home } => {
                    self.status = Status::Ready;
                    if self.remote.path.is_empty() {
                        self.remote.path = home.clone();
                    }
                    self.home = Some(home);
                    if let Some(path) = self.pending_dir.take().and_then(|d| self.resolve_home(&d)) {
                        self.remote.path = path;
                    }
                    self.list_remote();
                }
                Event::ListFailed { path, .. } if path != self.remote.path && self.completion_pending.remove(&path) => {
                    self.dir_cache.insert((true, path), (Instant::now(), Vec::new()));
                }
                Event::ListFailed { path, error } => {
                    if path == self.remote.path {
                        self.remote.loading = false;
                        // Back to where we were; the first listing (a remembered folder that is gone)
                        // falls back to the home directory.
                        let back = if self.remote.path_text.is_empty() || self.remote.path_text == path { self.home.clone() } else { Some(self.remote.path_text.clone()) };
                        if let Some(back) = back.filter(|b| *b != path) {
                            self.remote.path = back;
                            self.list_remote();
                        }
                    }
                    self.error = Some(error);
                }
                Event::Listing { path, entries } if path != self.remote.path && self.completion_pending.remove(&path) => {
                    let dirs = entries.into_iter().map(|e| (e.name, e.is_dir)).collect();
                    self.dir_cache.insert((true, path), (Instant::now(), dirs));
                }
                Event::Listing { path, entries } => {
                    if path == self.remote.path {
                        self.remote.set_entries(entries);
                        self.remote.loading = false;
                        self.remote.path_text = path;
                    }
                }
                Event::Changed => self.list_remote(),
                Event::DirSize { path, result } => {
                    self.dir_sizes.insert((Side::Remote, path), Some(result));
                }
                // Asked first: the move comes again once answered.
                Event::MoveConflict { id, from, dir, existing } => {
                    self.pending.retain(|t| t.id != id);
                    self.transfers.retain(|t| t.id != id);
                    self.dialog = Some(Dialog::MoveConflict { side: Side::Remote, from, dir, existing });
                }
                Event::Error(e) => self.error = Some(e),
                Event::Range { path, result } => {
                    if let Some(viewer) = self.viewer.as_mut().filter(|v| v.remote && v.path == path) {
                        viewer.range_arrived(result);
                    }
                }
                Event::FileProgress { path, done, total } => {
                    if let Some(view) = self.image.as_mut().filter(|v| v.remote) {
                        view.progress(&path, done, total);
                    }
                    if let Some(editor) = self.editor.as_mut().filter(|e| e.remote && e.path == path) {
                        editor.progress = Some((done, total));
                    }
                }
                Event::FileRead { path, result } => {
                    if let (Some(view), Some(ctx)) = (self.image.as_mut().filter(|v| v.remote), &self.ctx) {
                        view.arrived(ctx, &path, result.map(|(data, _)| data));
                    } else if let Some(editor) = self.editor.as_mut().filter(|e| e.remote && e.path == path) {
                        editor.loaded(result, t);
                    }
                }
                Event::Found { id, hits, done } => {
                    if let Some(search) = self.remote.search.as_mut().filter(|s| s.sftp == Some(id)) {
                        search.found(hits, done);
                    }
                }
                Event::FileWritten { path, result, conflict } => {
                    if let Some(editor) = self.editor.as_mut().filter(|e| e.remote && e.path == path) {
                        editor.saved(result, conflict, t);
                    }
                }
                Event::Progress { id, done, total, current } => {
                    if let Some(t) = self.transfers.iter_mut().chain(&mut self.pending).find(|t| t.id == id) {
                        // The speed counts from the actual start, not from the time it was queued.
                        if t.state == TransferState::Queued {
                            t.started = Instant::now();
                            t.sample = Some((t.started, 0));
                        }
                        // The speed of the last moments (each half second), for the time left.
                        let now = Instant::now();
                        match t.sample {
                            Some((at, before)) if now.duration_since(at).as_secs_f64() >= 0.5 => {
                                let speed = done.saturating_sub(before) as f64 / now.duration_since(at).as_secs_f64();
                                t.rate = if t.rate == 0.0 { speed } else { t.rate * 0.7 + speed * 0.3 };
                                t.sample = Some((now, done));
                            }
                            None => t.sample = Some((now, done)),
                            _ => {}
                        }
                        (t.done, t.total, t.current, t.state) = (done, total, current, TransferState::Running);
                    }
                }
                Event::Finished { id, result } => {
                    if let Some(done) = self.promise_done.remove(&id) {
                        let mut outcome = result.as_ref().map(|_| ()).map_err(Clone::clone);
                        // Kept beside the existing one: moved there under its free name.
                        if let Some((from, to)) = self.promise_moves.remove(&id) {
                            if outcome.is_ok() {
                                outcome = move_aside(&from, &to).map_err(|e| format!("{} : {e}", to.display()));
                                if let Err(e) = &outcome {
                                    self.error = Some(e.clone());
                                }
                            }
                            let _ = from.parent().map(std::fs::remove_dir_all);
                        }
                        let _ = done.send(outcome);
                    }
                    self.finish(id, result);
                    // Once the queue is done (not after each of its items).
                    if !self.busy() {
                        self.read_local();
                    }
                }
                Event::Closed(reason) => {
                    self.status = Status::Closed(reason);
                    for t in &mut self.transfers {
                        if matches!(t.state, TransferState::Queued | TransferState::Running) {
                            t.state = TransferState::Failed(String::new());
                        }
                    }
                }
            }
        }
        if matches!(self.status, Status::Closed(_)) {
            self.conn = None;
        }
    }

    fn panel(&mut self, side: Side) -> &mut Panel {
        match side {
            Side::Local => &mut self.local,
            Side::Remote => &mut self.remote,
        }
    }

    fn path_of(&self, side: Side, name: &str) -> String {
        match side {
            Side::Local => std::path::Path::new(&self.local.path).join(name).display().to_string(),
            Side::Remote => sftp::join(&self.remote.path, name),
        }
    }

    fn open_dir(&mut self, side: Side, path: String) {
        match side {
            Side::Local => {
                let previous = std::mem::replace(&mut self.local.path, path);
                self.local.selected.clear();
                self.read_local();
                if self.error.is_some() && !std::path::Path::new(&self.local.path).is_dir() {
                    self.local.path = previous;
                }
            }
            Side::Remote => {
                self.remote.path_text = std::mem::replace(&mut self.remote.path, path);
                self.remote.selected.clear();
                self.list_remote();
            }
        }
    }

    fn parent_of(side: Side, path: &str) -> String {
        match side {
            Side::Local => std::path::Path::new(path).parent().map(|p| p.display().to_string()).unwrap_or_else(|| path.to_owned()),
            Side::Remote => sftp::parent(path),
        }
    }

    /// Transfers `names` of `from` into the other side's `target` directory, asking first when some
    /// already exist there.
    fn transfer(&mut self, from: Side, names: Vec<String>, target: Option<String>) {
        if names.is_empty() || self.conn.is_none() {
            return;
        }
        let to = if from == Side::Local { Side::Remote } else { Side::Local };
        let target = target.unwrap_or_else(|| self.panel(to).path.clone());
        let existing: Vec<String> = if target == self.panel(to).path {
            let there: HashSet<&str> = self.panel(to).entries.iter().map(|e| e.name.as_str()).collect();
            names.iter().filter(|n| there.contains(n.as_str())).cloned().collect()
        } else {
            Vec::new()
        };
        match (existing.is_empty(), session_choice()) {
            (true, _) => self.start_transfer(from, names, target, false),
            (false, Some(overwrite)) => self.start_transfer(from, names, target, overwrite),
            (false, None) => self.dialog = Some(Dialog::Conflict { from, names, target, existing }),
        }
    }

    /// One transfer (and one line in the queue) per item: they run one after the other.
    fn start_transfer(&mut self, from: Side, names: Vec<String>, target: String, overwrite: bool) {
        let to = if from == Side::Local { Side::Remote } else { Side::Local };
        self.panel(to).arriving(&target, names.iter().cloned());
        for name in names {
            let id = self.next_id;
            self.next_id += 1;
            let path = self.path_of(from, &name);
            let request = match from {
                Side::Local => Request::Upload { id, local: vec![path.into()], remote_dir: target.clone(), overwrite },
                Side::Remote => Request::Download { id, remote: vec![path], local_dir: target.clone().into(), overwrite },
            };
            self.send(request);
            self.transfers.push(Transfer::new(id, if from == Side::Local { Kind::Upload } else { Kind::Download }, name, TransferState::Queued));
        }
    }

    /// Rows dragged out of the window, the button still down: handed over to the system, to be dropped
    /// in the Finder or another app.
    fn drag_out(&mut self, ctx: &egui::Context) {
        let Some(payload) = egui::DragAndDrop::payload::<FilesDrag>(ctx) else { return };
        let window = ctx.content_rect();
        let outside = ctx.input(|i| i.pointer.latest_pos()).is_none_or(|p| !window.shrink(2.0).contains(p));
        if !outside || payload.names.is_empty() || !crate::dragout::button_down() {
            return;
        }
        egui::DragAndDrop::clear_payload(ctx);
        ctx.stop_dragging();
        match payload.from {
            Side::Local => {
                let paths: Vec<std::path::PathBuf> = payload.names.iter().map(|n| std::path::Path::new(&self.local.path).join(n)).collect();
                crate::dragout::start_files(&paths);
            }
            Side::Remote if self.conn.is_none() || self.preparing.is_some() => {}
            Side::Remote if crate::dragout::PROMISES => {
                let items = payload
                    .names
                    .iter()
                    .map(|name| crate::dragout::RemoteItem { name: name.clone(), is_dir: self.remote.entries.iter().any(|e| &e.name == name && e.is_dir) })
                    .collect();
                let wake_ctx = ctx.clone();
                if let Some(asks) = crate::dragout::start_promises(items, std::sync::Arc::new(move || wake_ctx.request_repaint())) {
                    let paths = payload.names.iter().map(|n| self.path_of(Side::Remote, n)).collect();
                    // AppKit keeps the latest drags' promises (see dragout): so do we.
                    if self.promised.len() >= 16 {
                        self.promised.remove(0);
                    }
                    self.promised.push((paths, asks));
                }
            }
            // Downloaded to a temporary folder first: dragged out once there (if still held).
            Side::Remote => {
                let dir = drag_out_dir();
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    self.error = Some(format!("{} : {e}", dir.display()));
                    return;
                }
                let id = self.next_id;
                self.next_id += 1;
                let remote = payload.names.iter().map(|n| self.path_of(Side::Remote, n)).collect();
                self.send(Request::Download { id, remote, local_dir: dir.clone(), overwrite: true });
                let label = if payload.names.len() == 1 { payload.names[0].clone() } else { format!("{} …", payload.names[0]) };
                self.transfers.push(Transfer::new(id, Kind::Download, label, TransferState::Queued));
                self.preparing = Some((id, payload.names.iter().map(|n| dir.join(n)).collect()));
            }
        }
    }

    /// Opens `name` of `side` with a program: a remote file once downloaded to a temporary folder.
    fn open_with(&mut self, side: Side, name: &str, how: OpenWith) {
        let path = self.path_of(side, name);
        if side == Side::Local {
            how.launch(std::path::Path::new(&path));
            return;
        }
        let dir = drag_out_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.error = Some(format!("{} : {e}", dir.display()));
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.send(Request::Download { id, remote: vec![path], local_dir: dir.clone(), overwrite: true });
        self.transfers.push(Transfer::new(id, Kind::Download, name.to_owned(), TransferState::Queued));
        self.opening.push((id, dir.join(name), how));
    }

    /// Downloaded files to open: opened once there.
    fn poll_opening(&mut self) {
        let transfers = &self.transfers;
        self.opening.retain(|(id, path, how)| match transfers.iter().find(|t| t.id == *id).map(|t| &t.state) {
            Some(TransferState::Done(_)) => {
                how.launch(path);
                false
            }
            Some(TransferState::Queued | TransferState::Running) => true,
            _ => false,
        });
    }

    /// Promised items to download where they were dropped; prepared ones to drag out once downloaded.
    fn poll_drag_out(&mut self) {
        for (paths, asks) in &self.promised {
            for crate::dragout::Ask::Download { index, dir, done } in asks.try_iter() {
                match paths.get(index) {
                    Some(path) => self.promise_queue.push_back(PromiseAsk { path: path.clone(), dir, done }),
                    None => {
                        let _ = done.send(Err("unknown item".into()));
                    }
                }
            }
        }
        // Downloaded at once, unless the name is taken there: then asked (one at a time).
        while self.dialog.is_none() {
            let Some(ask) = self.promise_queue.pop_front() else { break };
            if ask.dir.join(ask.name()).symlink_metadata().is_ok() {
                self.dialog = Some(Dialog::PromiseConflict(ask));
            } else {
                self.download_promise(ask, PromiseChoice::Replace);
            }
        }

        let Some((id, _)) = &self.preparing else { return };
        let state = self.transfers.iter().find(|t| t.id == *id).map(|t| t.state.clone());
        match state {
            Some(TransferState::Done(_)) => {
                if let Some((_, paths)) = self.preparing.take()
                    && crate::dragout::button_down()
                {
                    crate::dragout::start_files(&paths);
                }
            }
            Some(TransferState::Queued | TransferState::Running) => {
                // Let go before the files are there: no drag any more.
                if !crate::dragout::button_down() {
                    if let Some(conn) = &self.conn {
                        conn.cancel(*id);
                    }
                    self.preparing = None;
                } else if let Some(ctx) = &self.ctx {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                }
            }
            _ => self.preparing = None,
        }
    }

    /// Downloads a promised item where it was dropped: over the item there, or beside it.
    fn download_promise(&mut self, ask: PromiseAsk, choice: PromiseChoice) {
        if self.conn.is_none() {
            let _ = ask.done.send(Err("disconnected".into()));
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let name = ask.name().to_owned();
        let local_dir = match choice {
            PromiseChoice::Replace => ask.dir.clone(),
            // Downloaded aside, then moved in under a free name ("a (1).txt").
            PromiseChoice::KeepBoth => {
                let aside = drag_out_dir();
                if let Err(e) = std::fs::create_dir_all(&aside) {
                    let _ = ask.done.send(Err(e.to_string()));
                    return;
                }
                let free = numbered_name(&name, |n| ask.dir.join(n).symlink_metadata().is_ok());
                self.promise_moves.insert(id, (aside.join(&name), ask.dir.join(free)));
                aside
            }
        };
        self.send(Request::Download { id, remote: vec![ask.path], local_dir, overwrite: true });
        self.transfers.push(Transfer::new(id, Kind::Download, name, TransferState::Queued));
        self.promise_done.insert(id, ask.done);
    }

    fn mkdir(&mut self, side: Side, name: &str) {
        let path = self.path_of(side, name);
        match side {
            Side::Local => {
                if let Err(e) = std::fs::create_dir(&path) {
                    self.error = Some(format!("{path} : {e}"));
                }
                self.read_local();
            }
            Side::Remote => self.send(Request::Mkdir(path)),
        }
    }

    /// Creates an empty file and opens it in the editor.
    fn new_file(&mut self, side: Side, name: &str, t: &Strings) {
        let path = self.path_of(side, name);
        match side {
            Side::Local => {
                // create_new: never over an existing file.
                if let Err(e) = std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                    self.error = Some(format!("{path} : {e}"));
                    return;
                }
                self.read_local();
            }
            // The editor's read comes after the creation (requests are handled in order).
            Side::Remote => self.send(Request::CreateFile(path)),
        }
        self.edit(side, name, t);
    }

    /// Makes a zip of `names` next to them: "name.zip" for one item, "Archive.zip" for several. On the
    /// server, with its `zip` (or Python's zipfile): nothing goes through this computer.
    fn compress(&mut self, side: Side, names: Vec<String>, t: &Strings) {
        if names.is_empty() {
            return;
        }
        let taken: HashSet<String> = self.panel(side).entries.iter().map(|e| e.name.clone()).collect();
        let stem = if names.len() == 1 { names[0].clone() } else { t.files_archive.to_owned() };
        let out = (1..).map(|n| if n == 1 { format!("{stem}.zip") } else { format!("{stem} {n}.zip") }).find(|c| !taken.contains(c)).unwrap();
        let dir = self.panel(side).path.clone();
        let id = self.next_id;
        self.next_id += 1;
        match side {
            Side::Local => {
                let (tx, rx) = std::sync::mpsc::channel();
                let ctx = self.ctx.clone();
                let (dir, names, out) = (std::path::PathBuf::from(dir), names, out.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(zip_local(&dir, &names, &out));
                    if let Some(ctx) = ctx {
                        ctx.request_repaint();
                    }
                });
                self.jobs.push((id, side, rx));
            }
            Side::Remote => {
                if self.ssh_host.is_none() {
                    return;
                }
                self.run_on_server(id, zip_script(&dir, &names, &out), None, t);
            }
        }
        self.transfers.push(Transfer::new(id, Kind::Zip, out, TransferState::Running));
    }

    /// Extracts each zip of `names` next to it, into a folder named after it ("a.zip" → "a", "a 2"...);
    /// an archive holding a single item (a folder zipped) gives that item, when its name is free.
    fn extract(&mut self, side: Side, names: Vec<String>, t: &Strings) {
        let mut taken: HashSet<String> = self.panel(side).entries.iter().map(|e| e.name.clone()).collect();
        let dir = self.panel(side).path.clone();
        for name in names.into_iter().filter(|n| is_zip(n)) {
            let stem = &name[..name.len() - 4];
            let out = (1..).map(|n| if n == 1 { stem.to_owned() } else { format!("{stem} {n}") }).find(|c| !taken.contains(c)).unwrap();
            taken.insert(out.clone());
            let id = self.next_id;
            self.next_id += 1;
            match side {
                Side::Local => {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let ctx = self.ctx.clone();
                    let (dir, name, out) = (std::path::PathBuf::from(&dir), name.clone(), out.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(unzip_local(&dir, &name, &out));
                        if let Some(ctx) = ctx {
                            ctx.request_repaint();
                        }
                    });
                    self.jobs.push((id, side, rx));
                }
                Side::Remote => {
                    if self.ssh_host.is_none() {
                        return;
                    }
                    self.run_on_server(id, unzip_script(&dir, &name, &out), None, t);
                }
            }
            self.transfers.push(Transfer::new(id, Kind::Unzip, name, TransferState::Running));
        }
    }

    /// Runs `script` with sh on the server, in the background, as the work of line `id`: nothing goes
    /// through this computer. `fallback`: sent to the SFTP session instead if the account has no shell.
    fn run_on_server(&mut self, id: u64, script: String, fallback: Option<Request>, t: &Strings) {
        let Some(host) = self.ssh_host.clone() else { return };
        let askpass = self.askpass.clone();
        let no_zip = t.files_no_zip;
        let no_unzip = t.files_no_unzip;
        let read_only = t.files_read_only_dir;
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = exec_script(&host, askpass.as_ref(), &script).and_then(|o| {
                let err = String::from_utf8_lossy(&o.stderr);
                match o.status.code() {
                    _ if o.status.success() => Ok(()),
                    Some(127) if err.contains("RONNIE_NO_ZIP") => Err(no_zip.to_owned()),
                    Some(127) if err.contains("RONNIE_NO_UNZIP") => Err(no_unzip.to_owned()),
                    Some(126) if err.contains("RONNIE_READ_ONLY") => Err(read_only.to_owned()),
                    // On one line: the queue's bar has room for one.
                    _ => Err(err.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" · ").chars().take(300).collect()),
                }
            });
            let _ = tx.send(result);
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        self.jobs.push((id, Side::Remote, rx));
        if let Some(fallback) = fallback {
            self.fallbacks.insert(id, fallback);
        }
    }

    fn poll_jobs(&mut self, t: &Strings) {
        let mut finished = Vec::new();
        self.jobs.retain(|(id, side, rx)| match rx.try_recv() {
            Ok(result) => {
                finished.push((*id, *side, result));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                finished.push((*id, *side, Err(String::new())));
                false
            }
        });
        for (id, side, result) in finished {
            let fallback = self.fallbacks.remove(&id);
            if result.as_ref().is_err_and(|e| e == NO_SHELL) {
                // The same line goes on through SFTP.
                if let Some(request) = fallback {
                    self.send(request);
                    continue;
                }
                self.finish(id, Err(t.files_no_shell.to_owned()));
                continue;
            }
            self.finish(id, result.map(|_| 0));
            match side {
                Side::Local => self.read_local(),
                Side::Remote => self.list_remote(),
            }
        }
    }

    /// A change that may take a while: it gets a line in the queue if still going after SHOW_AFTER.
    fn start_op(&mut self, kind: Kind, paths: &[String]) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let label = paths.iter().map(|p| p.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(p)).collect::<Vec<_>>().join(", ");
        self.pending.push(Transfer::new(id, kind, label, TransferState::Running));
        id
    }

    /// Runs `work` on another thread (a big folder doesn't freeze the window), as a change of the queue.
    fn local_op(&mut self, kind: Kind, paths: &[String], work: impl FnOnce() -> ZipResult + Send + 'static) {
        let id = self.start_op(kind, paths);
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        self.jobs.push((id, Side::Local, rx));
    }

    /// A line's work is over.
    fn finish(&mut self, id: u64, result: Result<u64, String>) {
        if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id) {
            t.took = Some(t.started.elapsed());
            t.state = match result {
                Ok(n) => TransferState::Done(n),
                Err(e) => TransferState::Failed(e),
            };
            return;
        }
        // Done before its line showed, or a job without one (files copied from the Finder): only an error is told.
        self.pending.retain(|t| t.id != id);
        if let Err(e) = result
            && !e.is_empty()
            && e != "cancelled"
        {
            self.error = Some(e);
        }
    }

    /// The changes still going on after SHOW_AFTER get their line in the queue.
    fn show_pending(&mut self) {
        let now = Instant::now();
        while let Some(i) = self.pending.iter().position(|t| now.duration_since(t.started) >= SHOW_AFTER) {
            let t = self.pending.remove(i);
            self.transfers.push(t);
        }
        if let (false, Some(ctx)) = (self.pending.is_empty(), &self.ctx) {
            ctx.request_repaint_after(SHOW_AFTER);
        }
    }

    /// Copies each item next to itself: "a copie.txt", "a copie 2.txt"...
    fn duplicate(&mut self, side: Side, names: &[String], t: &Strings) {
        let mut taken: HashSet<String> = self.panel(side).entries.iter().map(|e| e.name.clone()).collect();
        let mut pairs = Vec::new();
        for name in names {
            let copy = copy_name(name, t.copy_suffix, &taken);
            taken.insert(copy.clone());
            pairs.push((self.path_of(side, name), self.path_of(side, &copy)));
        }
        self.copy_paths(side, pairs, false, t);
    }

    /// Copies the items at paths `from` into folder `dir`, under their names; those already there are
    /// asked about first (unless answered for the session).
    fn copy_into(&mut self, side: Side, from: Vec<String>, dir: &str, t: &Strings) {
        let names: Vec<String> = from.iter().map(|p| Self::name_of(side, p)).collect();
        let pairs: Vec<(String, String)> = from
            .into_iter()
            .zip(&names)
            .map(|(path, name)| {
                let to = match side {
                    Side::Local => std::path::Path::new(dir).join(name).display().to_string(),
                    Side::Remote => sftp::join(dir, name),
                };
                (path, to)
            })
            .collect();
        // The folder was just shown by the dialog: its listing is known (else cp refuses what exists).
        let existing: Vec<String> = match side {
            Side::Local => pairs.iter().zip(&names).filter(|((_, to), _)| std::path::Path::new(to).symlink_metadata().is_ok()).map(|(_, n)| n.clone()).collect(),
            Side::Remote => {
                let there: HashSet<String> = self.remote_entries(dir).unwrap_or_default().into_iter().map(|(n, _)| n).collect();
                names.iter().filter(|n| there.contains(*n)).cloned().collect()
            }
        };
        match (existing.is_empty(), session_choice()) {
            (true, _) => self.copy_paths(side, pairs, false, t),
            (false, Some(replace)) => self.copy_now(side, pairs, &existing, replace, t),
            (false, None) => self.dialog = Some(Dialog::CopyConflict { side, pairs, existing }),
        }
    }

    /// Copies, the items whose names are `existing` where they go replaced (folders merged), or left out.
    fn copy_now(&mut self, side: Side, mut pairs: Vec<(String, String)>, existing: &[String], replace: bool, t: &Strings) {
        if !replace {
            pairs.retain(|(_, to)| !existing.contains(&Self::name_of(side, to)));
            if pairs.is_empty() {
                return;
            }
        }
        self.copy_paths(side, pairs, replace, t);
    }

    /// Copies each `from` to its `to`, in the background. What exists there: replaced if `replace` (a
    /// folder merged with a folder), else an error.
    fn copy_paths(&mut self, side: Side, pairs: Vec<(String, String)>, replace: bool, t: &Strings) {
        let froms: Vec<String> = pairs.iter().map(|(from, _)| from.clone()).collect();
        match side {
            Side::Local => {
                let into_itself = t.files_into_itself;
                self.local_op(Kind::Copy, &froms, move || {
                    for (from, to) in &pairs {
                        let (from, to) = (std::path::Path::new(from), std::path::Path::new(to));
                        // Into one of its own folders: the copy would go on copying itself.
                        if from.is_dir() && !from.is_symlink() && to.starts_with(from) {
                            return Err(format!("{} : {into_itself}", from.display()));
                        }
                        let copied = if replace { copy_local_over(from, to) } else { copy_local(from, to) };
                        copied.map_err(|e| format!("{} : {e}", from.display()))?;
                    }
                    Ok(())
                });
            }
            // With cp on the server (fast: nothing goes through this computer), else through SFTP.
            Side::Remote => {
                let id = self.start_op(Kind::Copy, &froms);
                if self.ssh_host.is_some() {
                    self.run_on_server(id, copy_script(&pairs, replace), Some(Request::Copy { id, pairs, replace }), t);
                } else {
                    self.send(Request::Copy { id, pairs, replace });
                }
            }
        }
    }

    fn rename(&mut self, side: Side, from: &str, to: &str) {
        let (a, b) = (self.path_of(side, from), self.path_of(side, to));
        match side {
            Side::Local => {
                if let Err(e) = std::fs::rename(&a, &b) {
                    self.error = Some(format!("{a} : {e}"));
                }
                self.read_local();
            }
            Side::Remote => self.send(Request::Rename(a, b)),
        }
    }

    /// Counts what folders `names` hold, in the background.
    fn count_sizes(&mut self, side: Side, names: &[String], ctx: Option<egui::Context>) {
        let paths: Vec<String> = names.iter().map(|n| self.path_of(side, n)).collect();
        for path in &paths {
            self.dir_sizes.insert((side, path.clone()), None);
        }
        match side {
            // With the server's find: a folder of thousands goes in a second, where SFTP asks for each one.
            Side::Remote => {
                let Some(host) = self.ssh_host.clone() else { return self.send(Request::DirSize(paths)) };
                for path in paths {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let (script, host, askpass, ctx) = (size_script(&path), host.clone(), self.askpass.clone(), ctx.clone());
                    let _ = std::thread::Builder::new().name("dir-size".into()).spawn(move || {
                        let total = exec_script(&host, askpass.as_ref(), &script).and_then(|o| {
                            let out = String::from_utf8_lossy(&o.stdout);
                            o.status.success().then(|| out.lines().last().and_then(|l| l.trim().parse().ok())).flatten().ok_or_else(String::new)
                        });
                        let _ = tx.send(total);
                        if let Some(ctx) = ctx {
                            ctx.request_repaint();
                        }
                    });
                    self.remote_sizing.push((path, rx));
                }
            }
            Side::Local => {
                for path in paths {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let (p, ctx) = (path.clone(), ctx.clone());
                    let _ = std::thread::Builder::new().name("dir-size".into()).spawn(move || {
                        let _ = tx.send(local_dir_size(std::path::Path::new(&p)).map_err(|e| e.to_string()));
                        if let Some(ctx) = ctx {
                            ctx.request_repaint();
                        }
                    });
                    self.local_sizing.push((path, rx));
                }
            }
        }
    }

    fn name_of(side: Side, path: &str) -> String {
        match side {
            Side::Local => std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            Side::Remote => path.trim_end_matches('/').rsplit('/').next().unwrap_or(path).to_owned(),
        }
    }

    /// Moves `names` (in the panel's folder) into folder `dir` (a path: a subfolder, or the one above);
    /// what already exists there is asked about first (unless answered for the session).
    /// Files dragged from the Finder (or another app) and dropped into `dir`: copied there on this
    /// computer, sent there on the server. Names already there: replace or skip, asked.
    fn import(&mut self, side: Side, paths: Vec<std::path::PathBuf>, dir: String, t: &Strings) {
        if side == Side::Remote && self.conn.is_none() {
            return;
        }
        let names: Vec<String> = paths.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
        let existing: Vec<String> = match side {
            Side::Local => names.iter().filter(|n| std::path::Path::new(&dir).join(n).symlink_metadata().is_ok()).cloned().collect(),
            // Known for the folder shown; elsewhere the server skips or replaces as answered.
            Side::Remote if dir == self.remote.path => {
                let there: HashSet<&str> = self.remote.entries.iter().map(|e| e.name.as_str()).collect();
                names.iter().filter(|n| there.contains(n.as_str())).cloned().collect()
            }
            Side::Remote => Vec::new(),
        };
        match (existing.is_empty(), session_choice()) {
            (true, choice) => self.import_now(side, paths, dir, choice.unwrap_or(false), t),
            (false, Some(overwrite)) => self.import_now(side, paths, dir, overwrite, t),
            (false, None) => self.dialog = Some(Dialog::ImportConflict { side, paths, dir, existing }),
        }
    }

    fn import_now(&mut self, side: Side, paths: Vec<std::path::PathBuf>, dir: String, overwrite: bool, t: &Strings) {
        match side {
            // In the background: a big folder doesn't freeze the window.
            Side::Local => {
                let id = self.next_id;
                self.next_id += 1;
                let (tx, rx) = std::sync::mpsc::channel();
                let ctx = self.ctx.clone();
                let into_itself = t.files_into_itself;
                std::thread::spawn(move || {
                    let result = (|| {
                        for from in &paths {
                            let Some(name) = from.file_name() else { continue };
                            let to = std::path::Path::new(&dir).join(name);
                            // Onto itself (dropped where it already is): nothing to do.
                            if to == *from {
                                continue;
                            }
                            // Into one of its own folders: the copy would go on copying itself.
                            if from.is_dir() && !from.is_symlink() && to.starts_with(from) {
                                return Err(format!("{} : {into_itself}", from.display()));
                            }
                            if to.symlink_metadata().is_ok() {
                                if !overwrite {
                                    continue;
                                }
                                let gone = if to.is_dir() && !to.is_symlink() { std::fs::remove_dir_all(&to) } else { std::fs::remove_file(&to) };
                                gone.map_err(|e| format!("{} : {e}", to.display()))?;
                            }
                            copy_local(from, &to).map_err(|e| format!("{} : {e}", from.display()))?;
                        }
                        Ok(())
                    })();
                    let _ = tx.send(result);
                    if let Some(ctx) = ctx {
                        ctx.request_repaint();
                    }
                });
                self.jobs.push((id, Side::Local, rx));
            }
            // One line per item in the queue, as a transfer from the local panel.
            Side::Remote => {
                for path in paths {
                    let id = self.next_id;
                    self.next_id += 1;
                    let label = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.send(Request::Upload { id, local: vec![path], remote_dir: dir.clone(), overwrite });
                    self.transfers.push(Transfer::new(id, Kind::Upload, label, TransferState::Queued));
                }
            }
        }
    }

    fn move_into(&mut self, side: Side, names: &[String], dir: &str) {
        let from = names.iter().map(|n| self.path_of(side, n)).collect();
        self.move_paths(side, from, dir);
    }

    /// Moves the items at paths `from` into folder `dir`, asking first when some names exist there.
    fn move_paths(&mut self, side: Side, from: Vec<String>, dir: &str) {
        let from: Vec<String> = from.into_iter().filter(|p| p != dir).collect();
        let dir = dir.to_owned();
        self.panel(side).selected.clear();
        let names = from.iter().map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p).to_owned());
        self.panel(side).arriving(&dir, names);
        match side {
            Side::Local => {
                let names = from.iter().filter_map(|p| std::path::Path::new(p).file_name()).map(|n| n.to_string_lossy().into_owned());
                let existing: Vec<String> = names.filter(|n| std::path::Path::new(&dir).join(n).symlink_metadata().is_ok()).collect();
                match (existing.is_empty(), session_choice()) {
                    (true, _) => self.move_now(side, from, dir, false),
                    (false, Some(overwrite)) => self.move_now(side, from, dir, overwrite),
                    (false, None) => self.dialog = Some(Dialog::MoveConflict { side, from, dir, existing }),
                }
            }
            // The server tells which exist (MoveConflict), unless answered for the session.
            Side::Remote => {
                let id = self.start_op(Kind::Move, &from);
                self.send(Request::Move { id, from, dir, overwrite: session_choice() });
            }
        }
    }

    fn move_now(&mut self, side: Side, from: Vec<String>, dir: String, overwrite: bool) {
        match side {
            Side::Local => {
                for path in &from {
                    let path = std::path::Path::new(path);
                    let Some(name) = path.file_name() else { continue };
                    if let Err(e) = move_local(path, &std::path::Path::new(&dir).join(name), overwrite) {
                        self.error = Some(format!("{} : {e}", path.display()));
                        break;
                    }
                }
                self.read_local();
            }
            Side::Remote => {
                let id = self.start_op(Kind::Move, &from);
                self.send(Request::Move { id, from, dir, overwrite: Some(overwrite) });
            }
        }
    }

    fn delete(&mut self, side: Side, names: &[String], t: &Strings) {
        let paths: Vec<String> = names.iter().map(|n| self.path_of(side, n)).collect();
        match side {
            Side::Local => self.local_op(Kind::Delete, &paths.clone(), move || {
                let mut outcome = Ok(());
                for path in paths {
                    let p = std::path::Path::new(&path);
                    let result = if p.is_dir() && !p.is_symlink() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
                    if let Err(e) = result {
                        outcome = Err(format!("{path} : {e}"));
                    }
                }
                outcome
            }),
            // With rm on the server (one command instead of a request per item), else through SFTP.
            Side::Remote => {
                let id = self.start_op(Kind::Delete, &paths);
                match remove_script(&paths) {
                    Some(script) if self.ssh_host.is_some() => self.run_on_server(id, script, Some(Request::Remove { id, paths }), t),
                    _ => self.send(Request::Remove { id, paths }),
                }
            }
        }
    }

    /// The whole view. Returns what the tab should do (show the terminal, reconnect).
    pub fn ui(&mut self, ui: &mut Ui, rect: Rect, theme: &Theme, t: &Strings, host_name: &str) -> FilesAction {
        let mut action = FilesAction::None;
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
        let ui = &mut ui;
        ui.painter().rect_filled(rect, 0.0, theme.bg);

        // Toolbar.
        let bar = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 34.0));
        ui.painter().rect_filled(bar, 0.0, theme.chrome_bg);
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar.shrink2(Vec2::new(10.0, 4.0))).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            let (icon, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            paint_file_icon(ui.painter(), icon, "", true, false, None, theme);
            ui.label(egui::RichText::new(host_name).size(14.0).strong());
            ui.add_space(8.0);
            let (text, color) = match &self.status {
                _ if self.host.is_none() => (String::new(), theme.text_muted),
                Status::Connecting => (t.files_connecting.to_owned(), theme.text_muted),
                Status::Ready => (t.files_connected.to_owned(), theme.ansi[2]),
                Status::Closed(_) => (t.files_disconnected.to_owned(), theme.ansi[1]),
            };
            ui.label(egui::RichText::new(text).size(12.5).color(color));
            if let Status::Closed(reason) = self.host.and(Some(&self.status)).unwrap_or(&Status::Ready) {
                if !reason.is_empty() {
                    ui.label(egui::RichText::new("ⓘ").color(theme.ansi[1])).on_hover_text(reason);
                }
                if ui.button(format!("↻  {}", t.reconnect)).clicked() {
                    action = FilesAction::Reconnect;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(egui::RichText::new(format!("⌨  {}", t.files_terminal)).size(13.0)).clicked() {
                    action = FilesAction::ShowTerminal;
                }
                ui.add_space(6.0);
                if ui.button("↻").on_hover_text(t.files_refresh).clicked() {
                    self.read_local();
                    self.list_remote();
                }
                ui.checkbox(&mut self.show_hidden, egui::RichText::new(t.files_hidden).size(12.5));
            });
        });

        // Panels, with the transfer buttons between them, and the queue below.
        let local_only = self.host.is_none();
        let max_queue_h = (rect.height() - bar.height() - 120.0).max(60.0);
        let queue_h = self.queue_h.unwrap_or(if local_only { 110.0 } else { 150.0_f32 }.min(rect.height() * 0.35)).clamp(60.0, max_queue_h);
        let body = Rect::from_min_max(Pos2::new(rect.min.x, bar.max.y), Pos2::new(rect.max.x, rect.max.y - queue_h));
        // Transfers: double-click a file, or drag from one panel to the other.
        let min_side = (body.width() * 0.15).min(220.0);
        let panel_w = if local_only { body.width() } else { (body.width() * self.split).clamp(min_side, body.width() - min_side) };
        let left = Rect::from_min_size(body.min, Vec2::new(panel_w, body.height()));
        let right = Rect::from_min_max(Pos2::new(left.max.x, body.min.y), body.max);

        if let Some(viewer) = &mut self.viewer {
            let area = Rect::from_min_max(Pos2::new(rect.min.x, bar.max.y), rect.max);
            match viewer.ui(ui, area, theme, t) {
                ViewerAction::None => {}
                ViewerAction::Close => self.viewer = None,
                ViewerAction::Edit => {
                    let (remote, path) = (viewer.remote, viewer.path.clone());
                    let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned();
                    self.viewer = None;
                    let mut editor = Box::new(Editor::opening(remote, path.clone(), name));
                    if remote {
                        self.send(Request::ReadFile(path));
                    } else {
                        editor.loaded(read_local_file(&path, t), t);
                    }
                    self.editor = Some(editor);
                }
            }
            return action;
        }
        if let Some(view) = &mut self.image {
            let area = Rect::from_min_max(Pos2::new(rect.min.x, bar.max.y), rect.max);
            let image_action = view.ui(ui, area, theme, t);
            let (side, name) = (if view.remote { Side::Remote } else { Side::Local }, view.name().to_owned());
            match image_action {
                ImageAction::None => {}
                ImageAction::Close => {
                    // The image last seen is the one selected.
                    self.image = None;
                    let panel = self.panel(side);
                    panel.selected = HashSet::from([name.clone()]);
                    panel.anchor = Some(name);
                }
                ImageAction::Delete => self.dialog = Some(Dialog::Delete { side, names: vec![name] }),
                ImageAction::Rename => self.dialog = Some(Dialog::Rename { side, from: name.clone(), text: name, fresh: true }),
            }
            self.dialog_ui(ui.ctx(), theme, t);
            return action;
        }
        // A file being edited takes the panels' and the queue's place.
        if let Some(editor) = &mut self.editor {
            let area = Rect::from_min_max(Pos2::new(rect.min.x, bar.max.y), rect.max);
            let editor_action = editor.ui(ui, area, theme, t);
            self.editor_action(editor_action, t);
            return action;
        }

        let connected = matches!(self.status, Status::Ready);
        if !connected && self.remote.search.is_some() {
            self.close_search(Side::Remote);
        }
        self.drive_searches(ui.ctx(), t);
        let local_out = self.panel_ui(ui, left.shrink(6.0), Side::Local, theme, t, connected);
        self.apply(local_out, t);
        if !local_only {
            let remote_out = self.panel_ui(ui, right.shrink(6.0), Side::Remote, theme, t, connected);
            self.apply(remote_out, t);
        }

        self.drag_out(ui.ctx());

        // Where the panels meet, and the queue's top edge: dragged to resize.
        if !local_only && let Some(dx) = super::git::splitter(ui, ui.id().with("files-split"), left.max.x, body.y_range(), theme) {
            self.split = ((left.max.x + dx - body.min.x) / body.width()).clamp(0.0, 1.0);
        }
        let queue = Rect::from_min_max(Pos2::new(rect.min.x, body.max.y), rect.max);
        self.queue_ui(ui, queue, theme, t);
        if let Some(dy) = row_splitter(ui, ui.id().with("files-queue-split"), queue.min.y, queue.x_range(), theme) {
            self.queue_h = Some((queue_h - dy).clamp(60.0, max_queue_h));
        }
        self.keyboard(ui, t);
        self.dialog_ui(ui.ctx(), theme, t);
        action
    }

    /// One panel: path bar, column headers, rows. Returns what the user did.
    fn panel_ui(&mut self, ui: &mut Ui, rect: Rect, side: Side, theme: &Theme, t: &Strings, connected: bool) -> PanelOut {
        let mut out = PanelOut::default();
        let (completion_head, suggestions) = self.path_suggestions(side);
        let local_only = self.host.is_none();
        let show_hidden = self.show_hidden;
        let active = self.active == side;
        let panel = self.panel(side);
        let frame_stroke = Stroke::new(1.0, if active { theme.accent.gamma_multiply(0.5) } else { theme.tab_hover });
        ui.painter().rect_stroke(rect, 6.0, frame_stroke, egui::StrokeKind::Inside);
        let inner = rect.shrink(6.0);

        // Title and path.
        let head = Rect::from_min_size(inner.min, Vec2::new(inner.width(), 52.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(head).layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
            let title = if side == Side::Local { t.files_local } else { t.files_remote };
            ui.label(egui::RichText::new(title.to_uppercase()).size(11.0).strong().color(theme.text_muted));
            ui.horizontal(|ui| {
                if ui.button("↑").on_hover_text(t.files_parent).clicked() {
                    out.go = Some(FileManager::parent_of(side, &panel.path));
                }
                if ui.button("🏠").on_hover_text(t.files_home).clicked() {
                    out.home = true;
                }
                let can_create = side == Side::Local || connected;
                let selection = panel.selection();
                if ui.add_enabled(can_create && !selection.is_empty(), egui::Button::new("📦")).on_hover_text(t.files_compress_hint).clicked() {
                    out.compress = Some(selection);
                }
                let searching = panel.search.is_some();
                if ui.add_enabled(side == Side::Local || connected, egui::Button::new("🔍").selected(searching)).on_hover_text(format!("{}   {}", t.files_search_hint, super::editor::shortcut_hint('F'))).clicked() {
                    out.search_toggle = true;
                }
                ui.add_enabled_ui(can_create, |ui| {
                    ui.menu_button("＋", |ui| {
                        if ui.button(t.files_new_file).clicked() {
                            out.dialog = Some(Dialog::NewFile { side, text: String::new(), fresh: true });
                            ui.close();
                        }
                        if ui.button(t.files_new_folder).clicked() {
                            out.dialog = Some(Dialog::Mkdir { side, text: String::new(), fresh: true });
                            ui.close();
                        }
                    })
                    .response
                    .on_hover_text(t.files_new);
                });
                let path_id = egui::Id::new(("files-path", side as u8));
                let suggesting = !suggestions.is_empty() && ui.memory(|m| m.has_focus(path_id));
                let (sel, touched) = &mut panel.completion;
                *sel = (*sel).min(suggestions.len().saturating_sub(1));
                let mut accept = None;
                if suggesting {
                    ui.input_mut(|i| {
                        if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                            (*sel, *touched) = ((*sel + 1) % suggestions.len(), true);
                        }
                        if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                            (*sel, *touched) = ((*sel + suggestions.len() - 1) % suggestions.len(), true);
                        }
                        if i.consume_key(Modifiers::NONE, Key::Tab) {
                            accept = Some(*sel);
                        }
                    });
                }
                let edit = ui.add(egui::TextEdit::singleline(&mut panel.path_text).id(path_id).font(FontId::monospace(12.5)).desired_width(f32::INFINITY));
                if edit.changed() {
                    panel.completion = (0, false);
                }
                if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    // Enter takes a suggestion picked with the arrows; otherwise goes to what is typed.
                    if suggesting && panel.completion.1 {
                        accept = Some(panel.completion.0);
                    } else {
                        out.go = Some(panel.path_text.trim().to_owned());
                    }
                }
                if suggesting {
                    let chosen = panel.completion.0;
                    let width = edit.rect.width().clamp(160.0, 380.0);
                    egui::Area::new(path_id.with("suggestions")).order(egui::Order::Foreground).fixed_pos(edit.rect.left_bottom() + Vec2::new(0.0, 2.0)).show(ui.ctx(), |ui| {
                        Frame::popup(ui.style()).fill(theme.chrome_bg).show(ui, |ui| {
                            ui.set_width(width);
                            for (i, name) in suggestions.iter().enumerate() {
                                let label = egui::RichText::new(format!("{}/", display_name(name))).monospace().size(12.5);
                                if ui.add_sized(Vec2::new(width, 20.0), egui::Button::selectable(i == chosen, label)).clicked() {
                                    accept = Some(i);
                                }
                            }
                            ui.label(egui::RichText::new(t.files_complete_hint).size(11.0).color(theme.text_muted));
                        });
                    });
                }
                if let Some(i) = accept.filter(|i| *i < suggestions.len()) {
                    panel.path_text = format!("{completion_head}{}/", suggestions[i]);
                    panel.completion = (0, false);
                    // Keep typing after it.
                    let mut state = egui::TextEdit::load_state(ui.ctx(), path_id).unwrap_or_default();
                    let end = egui::text::CCursor::new(panel.path_text.chars().count());
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                    state.store(ui.ctx(), path_id);
                    ui.memory_mut(|m| m.request_focus(path_id));
                }
            });
        });

        // The search, in place of the listing.
        if let Some(search) = panel.search.as_deref_mut() {
            let area = Rect::from_min_max(Pos2::new(inner.min.x, head.max.y + 2.0), inner.max);
            search_ui(ui, area, search, side, show_hidden, active, theme, t, &mut out);
            out.side = Some(side);
            return out;
        }

        // Column headers.
        let cols = Columns::new(inner.width(), side == Side::Remote);
        let header = Rect::from_min_size(Pos2::new(inner.min.x, head.max.y + 2.0), Vec2::new(inner.width(), 20.0));
        for (by, label, x, w) in [(SortBy::Name, t.files_name, 0.0, cols.name), (SortBy::Size, t.files_size, cols.size_x, cols.size), (SortBy::Modified, t.files_modified, cols.date_x, cols.date), (SortBy::Mode, t.files_mode, cols.mode_x, cols.mode)] {
            if w <= 0.0 {
                continue;
            }
            let r = Rect::from_min_size(header.min + Vec2::new(x, 0.0), Vec2::new(w, header.height()));
            let resp = ui.interact(r, ui.id().with(("files-col", side as u8, by as u8)), Sense::click());
            let arrow = if panel.sort.0 == by { if panel.sort.1 { " ▲" } else { " ▼" } } else { "" };
            ui.painter().text(r.left_center() + Vec2::new(4.0, 0.0), Align2::LEFT_CENTER, format!("{label}{arrow}"), FontId::proportional(11.5), if resp.hovered() { theme.text } else { theme.text_muted });
            if resp.clicked() {
                panel.sort = if panel.sort.0 == by { (by, !panel.sort.1) } else { (by, true) };
            }
        }

        // "..": the folder above (double-click to go there, drop items to move them there), fixed above
        // the rows; not at the root.
        let parent = FileManager::parent_of(side, &panel.path);
        let has_parent = parent != panel.path && !(side == Side::Remote && !connected);
        let up_row = Rect::from_min_size(Pos2::new(inner.min.x, header.max.y + 2.0), Vec2::new(inner.width(), if has_parent { 22.0 } else { 0.0 }));
        // Rows: only those on screen are laid out (folders can hold tens of thousands of entries).
        let list = Rect::from_min_max(Pos2::new(inner.min.x, up_row.max.y), inner.max);
        panel.ensure_order(show_hidden);
        let (count, loading) = (panel.order.len(), panel.loading);
        let drag_payload = egui::DragAndDrop::payload::<FilesDrag>(ui.ctx());
        // Files dragged from the Finder (or another app): where they would land, and those let go.
        let (os_hover, os_dropped) = ui.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect::<Vec<_>>()));
        let from_os = (os_hover || !os_dropped.is_empty()) && !(side == Side::Remote && !connected);
        let pointer = if os_hover || !os_dropped.is_empty() { drag_pointer(ui.ctx()) } else { ui.input(|i| i.pointer.interact_pos()) };
        if os_hover {
            // The system doesn't move the pointer during such a drag: asked again each frame.
            ui.ctx().request_repaint();
        }
        let mut drop_up = false;
        if has_parent {
            let resp = ui.interact(up_row, ui.id().with(("files-up", side as u8)), Sense::click());
            drop_up = (drag_payload.is_some() || from_os) && pointer.is_some_and(|p| up_row.contains(p));
            let fill = if drop_up { theme.accent.gamma_multiply(0.35) } else if resp.hovered() { theme.tab_hover } else { Color32::TRANSPARENT };
            ui.painter().rect_filled(up_row, 3.0, fill);
            paint_file_icon(ui.painter(), Rect::from_center_size(Pos2::new(up_row.min.x + 13.0, up_row.center().y), Vec2::splat(15.0)), "..", true, false, None, theme);
            ui.painter().text(Pos2::new(up_row.min.x + 26.0, up_row.center().y), Align2::LEFT_CENTER, "..", FontId::proportional(13.0), theme.text);
            if resp.on_hover_text(&parent).double_clicked() {
                out.go = Some(parent.clone());
            }
        }
        let released = ui.input(|i| i.pointer.any_released());
        let mut drop_into: Option<String> = None;
        // Empty space (under the rows): a click clears the selection, a right-click offers a new folder.
        let background = ui.interact(list, ui.id().with(("files-bg", side as u8)), Sense::click_and_drag());
        if background.clicked() {
            panel.selected.clear();
            out.focus = true;
        }
        if background.drag_started() {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                panel.marquee = Some((panel.order.len(), p));
                panel.selected.clear();
                out.focus = true;
            }
        }
        background.context_menu(|ui| {
            if ui.button(t.files_new_file).clicked() {
                out.dialog = Some(Dialog::NewFile { side, text: String::new(), fresh: true });
                ui.close();
            }
            if ui.button(t.files_new_folder).clicked() {
                out.dialog = Some(Dialog::Mkdir { side, text: String::new(), fresh: true });
                ui.close();
            }
            if ui.button(t.files_refresh).clicked() {
                out.refresh = true;
                ui.close();
            }
        });
        let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list).layout(egui::Layout::top_down(egui::Align::Min)));
        if side == Side::Remote && !connected && self.connecting() {
            // The server hasn't answered yet: not "not connected".
            super::loading::screen(&list_ui, list, theme, t.files_connecting_server, self.host_label.as_deref(), None);
        } else if side == Side::Remote && !connected {
            list_ui.label(egui::RichText::new(t.files_not_connected).size(12.5).color(theme.text_muted));
        } else if count == 0 {
            list_ui.label(egui::RichText::new(if loading { t.files_loading } else { t.files_empty }).size(12.5).color(theme.text_muted));
        }
        let visible = !(side == Side::Remote && !connected);
        // Sizes counted for folders shown here, by name.
        let here = self.panel(side).path.clone();
        let sizes: HashMap<String, Option<Result<u64, String>>> = self
            .dir_sizes
            .iter()
            .filter(|((s, path), _)| *s == side && Self::parent_of(side, path) == here)
            .map(|((_, path), size)| (Self::name_of(side, path), size.clone()))
            .collect();
        egui::ScrollArea::vertical().id_salt(("files-list", side as u8)).auto_shrink(false).show_rows(&mut list_ui, 22.0, if visible { count } else { 0 }, |ui, range| {
            let panel = self.panel(side);
            // Rows under the pointer and on screen, for the selection rectangle.
            let (mut under, mut first_row, mut last_row): (Option<usize>, Option<usize>, Option<(usize, f32)>) = (None, None, None);
            for position in range {
                let entry = panel.entries[panel.order[position]].clone();
                let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::click_and_drag());
                let selected = panel.selected.contains(&entry.name);
                // A folder under a drag: drop into it (from the other panel, or moved within this one; not
                // into one of the folders dragged).
                let dragged_here = from_os || drag_payload.as_ref().is_some_and(|p| p.from != side || !p.names.contains(&entry.name));
                let drop_target = entry.is_dir && dragged_here && pointer.is_some_and(|p| row.contains(p));
                if drop_target {
                    drop_into = Some(entry.name.clone());
                }
                let fill = if drop_target {
                    theme.accent.gamma_multiply(0.35)
                } else if selected {
                    theme.accent.gamma_multiply(if active { 0.30 } else { 0.18 })
                } else if resp.hovered() {
                    theme.tab_hover
                } else {
                    Color32::TRANSPARENT
                };
                ui.painter().rect_filled(row, 3.0, fill);
                let y = row.center().y;
                paint_file_icon(ui.painter(), Rect::from_center_size(Pos2::new(row.min.x + 13.0, y), Vec2::splat(15.0)), &entry.name, entry.is_dir, entry.is_link, entry.mode, theme);
                let mut job = egui::text::LayoutJob::simple_singleline(display_name(&entry.name), FontId::proportional(13.0), theme.text);
                job.wrap = egui::text::TextWrapping::truncate_at_width(cols.name - 36.0);
                let galley = ui.painter().layout_job(job);
                let name_end = row.min.x + 26.0 + galley.size().x;
                ui.painter().galley(Pos2::new(row.min.x + 26.0, y - galley.size().y / 2.0), galley, theme.text);
                if pointer.is_some_and(|p| p.y >= row.min.y && p.y < row.max.y) {
                    under = Some(position);
                }
                first_row.get_or_insert(position);
                last_row = Some((position, row.max.y));
                // A drag from beside the name (not on it): a selection rectangle, not a move.
                let marquee_start = resp.drag_started() && ui.input(|i| i.pointer.press_origin()).is_some_and(|p| p.x > name_end + 10.0);
                if marquee_start {
                    panel.marquee = Some((position, ui.input(|i| i.pointer.press_origin()).unwrap_or(row.min)));
                }
                let muted = FontId::proportional(12.0);
                if cols.size > 0.0 && !entry.is_dir {
                    ui.painter().text(Pos2::new(row.min.x + cols.size_x + cols.size - 6.0, y), Align2::RIGHT_CENTER, format_size(entry.size, t), muted.clone(), theme.text_muted);
                } else if let (true, Some(size)) = (cols.size > 0.0, sizes.get(&entry.name)) {
                    // A folder's size, counted on demand.
                    let text = match size {
                        None => "…".to_owned(),
                        Some(Ok(n)) => format_size(*n, t),
                        Some(Err(_)) => "?".to_owned(),
                    };
                    ui.painter().text(Pos2::new(row.min.x + cols.size_x + cols.size - 6.0, y), Align2::RIGHT_CENTER, text, muted.clone(), theme.accent.gamma_multiply(0.85));
                }
                if cols.date > 0.0 {
                    ui.painter().text(Pos2::new(row.min.x + cols.date_x + 4.0, y), Align2::LEFT_CENTER, format_time(entry.mtime), muted.clone(), theme.text_muted);
                }
                if cols.mode > 0.0 {
                    if let Some(mode) = entry.mode {
                        ui.painter().text(Pos2::new(row.min.x + cols.mode_x + 4.0, y), Align2::LEFT_CENTER, mode_string(mode, entry.is_dir), FontId::monospace(11.5), theme.text_muted);
                    }
                }

                // Selection: click, Cmd+click (toggle), Shift+click (range).
                if (resp.clicked() || resp.secondary_clicked() || resp.drag_started()) && !marquee_start {
                    out.focus = true;
                    let (cmd, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
                    if shift {
                        let names = panel.ordered_names();
                        let anchor = panel.anchor.as_ref().and_then(|a| names.iter().position(|n| n == a)).unwrap_or(0);
                        let (a, b) = (anchor.min(position), anchor.max(position));
                        panel.selected = names[a..=b].iter().cloned().collect();
                    } else if cmd && resp.clicked() {
                        if !panel.selected.remove(&entry.name) {
                            panel.selected.insert(entry.name.clone());
                        }
                        panel.anchor = Some(entry.name.clone());
                    } else if !selected || resp.clicked() {
                        panel.selected = HashSet::from([entry.name.clone()]);
                        panel.anchor = Some(entry.name.clone());
                    }
                }
                let resp = match &entry.owner {
                    Some(owner) if side == Side::Remote => resp.on_hover_text(format!("{}  ·  {owner}", display_name(&entry.name))),
                    _ => resp,
                };
                if resp.double_clicked() {
                    if entry.is_dir {
                        out.go = Some(match side {
                            Side::Local => std::path::Path::new(&panel.path).join(&entry.name).display().to_string(),
                            Side::Remote => sftp::join(&panel.path, &entry.name),
                        });
                    } else if local_only {
                        // Nothing to transfer to: a double click opens the file.
                        out.edit = Some(entry.name.clone());
                    } else {
                        out.transfer = Some(vec![entry.name.clone()]);
                    }
                }
                if resp.drag_started() && !marquee_start {
                    egui::DragAndDrop::set_payload(ui.ctx(), FilesDrag { from: side, names: panel.selection() });
                }
                resp.context_menu(|ui| {
                    ui.set_min_width(200.0);
                    // Built only while the menu is open.
                    let selection = panel.selection();
                    let other = if side == Side::Local { t.files_upload } else { t.files_download };
                    if !local_only && ui.add_enabled(connected, egui::Button::new(other)).clicked() {
                        out.transfer = Some(selection.clone());
                        ui.close();
                    }
                    let editable = !entry.is_dir && (side == Side::Local || connected);
                    if editable && selection.len() == 1 && viewable(&entry.name) {
                        if ui.button(format!("👁  {}", t.image_preview)).clicked() {
                            out.edit = Some(entry.name.clone());
                            ui.close();
                        }
                    } else if editable && selection.len() == 1 && ui.button(t.files_edit).clicked() {
                        out.edit = Some(entry.name.clone());
                        ui.close();
                    }
                    if editable && selection.len() == 1 && entry.size > 1024 * 1024 && ui.button(format!("👁  {}", t.viewer_open)).clicked() {
                        out.view = Some(entry.name.clone());
                        ui.close();
                    }
                    if editable && selection.len() == 1 {
                        let remote = side == Side::Remote;
                        let mut chosen = None;
                        let button = ui.button(t.open);
                        if (if remote { button.on_hover_text(t.files_open_remote) } else { button }).clicked() {
                            chosen = Some(OpenWith::Default);
                        }
                        ui.menu_button(t.files_open_with, |ui| {
                            ui.set_min_width(180.0);
                            // Asked only while this submenu is open.
                            let apps = if remote { crate::openwith::apps_for_name(&entry.name) } else { crate::openwith::apps_for(&std::path::Path::new(&panel.path).join(&entry.name)) };
                            for app in apps {
                                let label = if app.default { format!("{}  ({})", app.name, t.files_open_default) } else { app.name.clone() };
                                if ui.button(label).clicked() {
                                    chosen = Some(OpenWith::App(app));
                                }
                            }
                            ui.separator();
                            if ui.button(t.files_open_other).clicked() {
                                chosen = Some(OpenWith::Choose);
                            }
                        });
                        if let Some(how) = chosen {
                            out.open = Some((entry.name.clone(), how));
                            ui.close();
                        }
                    }
                    if entry.is_dir && ui.button(t.open).clicked() {
                        out.go = Some(match side {
                            Side::Local => std::path::Path::new(&panel.path).join(&entry.name).display().to_string(),
                            Side::Remote => sftp::join(&panel.path, &entry.name),
                        });
                        ui.close();
                    }
                    ui.separator();
                    if selection.len() == 1 && ui.button(t.rename).clicked() {
                        out.dialog = Some(Dialog::Rename { side, from: entry.name.clone(), text: entry.name.clone(), fresh: true });
                        ui.close();
                    }
                    for (label, copy) in [(t.files_move, false), (t.files_copy_to, true)] {
                        if ui.add_enabled(side == Side::Local || connected, egui::Button::new(label)).clicked() {
                            let path = |n: &String| match side {
                                Side::Local => std::path::Path::new(&panel.path).join(n).display().to_string(),
                                Side::Remote => sftp::join(&panel.path, n),
                            };
                            let from = selection.iter().map(path).collect();
                            out.dialog = Some(Dialog::Move { side, from, dir: panel.path.clone(), text: panel.path.clone(), copy });
                            ui.close();
                        }
                    }
                    if ui.add_enabled(side == Side::Local || connected, egui::Button::new(format!("📦  {}", t.files_compress))).clicked() {
                        out.compress = Some(selection.clone());
                        ui.close();
                    }
                    if selection.iter().all(|n| is_zip(n)) && ui.add_enabled(side == Side::Local || connected, egui::Button::new(format!("📂  {}", t.files_extract))).clicked() {
                        out.extract = Some(selection.clone());
                        ui.close();
                    }
                    if ui.add_enabled(side == Side::Local || connected, egui::Button::new(t.duplicate)).clicked() {
                        out.duplicate = Some(selection.clone());
                        ui.close();
                    }
                    // Windows has no such permissions on this computer.
                    if (side == Side::Remote || cfg!(unix)) && ui.button(t.files_permissions).clicked() {
                        let chosen: Vec<&Entry> = panel.entries.iter().filter(|e| selection.contains(&e.name)).collect();
                        let modes: Vec<Option<u32>> = chosen.iter().map(|e| e.mode).collect();
                        let any_dir = chosen.iter().any(|e| e.is_dir);
                        let owner = chosen.first().and_then(|e| e.owner.clone()).filter(|o| side == Side::Remote && chosen.iter().all(|e| e.owner.as_ref() == Some(o)));
                        out.dialog = Some(Dialog::Chmod { side, edit: Box::new(PermEdit::new(selection.clone(), &modes, any_dir, owner)) });
                        ui.close();
                    }
                    if ui.button(t.files_new_file).clicked() {
                        out.dialog = Some(Dialog::NewFile { side, text: String::new(), fresh: true });
                        ui.close();
                    }
                    if ui.button(t.files_new_folder).clicked() {
                        out.dialog = Some(Dialog::Mkdir { side, text: String::new(), fresh: true });
                        ui.close();
                    }
                    let dirs: Vec<String> = panel.entries.iter().filter(|e| e.is_dir && selection.contains(&e.name)).map(|e| e.name.clone()).collect();
                    if !dirs.is_empty() && (side == Side::Local || connected) && ui.button(format!("Σ  {}", t.files_dir_size)).clicked() {
                        out.sizes = Some(dirs);
                        out.ctx = Some(ui.ctx().clone());
                        ui.close();
                    }
                    if ui.button(t.files_copy_path).clicked() {
                        ui.ctx().copy_text(match side {
                            Side::Local => std::path::Path::new(&panel.path).join(&entry.name).display().to_string(),
                            Side::Remote => sftp::join(&panel.path, &entry.name),
                        });
                        ui.close();
                    }
                    if side == Side::Local && ui.button(t.open_location).clicked() {
                        config::reveal(&std::path::Path::new(&panel.path).join(&entry.name));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(egui::RichText::new(t.delete).color(theme.ansi[1])).clicked() {
                        out.dialog = Some(Dialog::Delete { side, names: selection.clone() });
                        ui.close();
                    }
                });
            }
            // The selection rectangle: every row between where it started and the pointer.
            if let (Some((origin, start)), Some(p)) = (panel.marquee, pointer) {
                if !ui.input(|i| i.pointer.primary_down()) {
                    panel.marquee = None;
                } else {
                    let current = match (under, first_row, last_row) {
                        (Some(u), _, _) => u,
                        (None, Some(first), _) if p.y < list.min.y => first,
                        (None, _, Some((_, bottom))) if p.y >= bottom => panel.order.len(),
                        _ => origin,
                    };
                    let (a, b) = (origin.min(current), origin.max(current));
                    let names = panel.ordered_names();
                    let b = b.min(names.len().saturating_sub(1));
                    panel.selected = if a < names.len() { names[a..=b].iter().cloned().collect() } else { HashSet::new() };
                    // Near the edges: the list scrolls.
                    if p.y < list.min.y + 16.0 {
                        ui.scroll_with_delta(Vec2::new(0.0, 10.0));
                    } else if p.y > list.max.y - 16.0 {
                        ui.scroll_with_delta(Vec2::new(0.0, -10.0));
                    }
                    let r = Rect::from_two_pos(start, p).intersect(list);
                    let painter = ui.painter().clone().with_clip_rect(list);
                    painter.rect_filled(r, 2.0, theme.accent.gamma_multiply(0.12));
                    painter.rect_stroke(r, 2.0, Stroke::new(1.0, theme.accent.gamma_multiply(0.7)), egui::StrokeKind::Inside);
                    ui.ctx().request_repaint();
                }
            }
        });

        // Dropped on a folder of the same panel (or ".."): moved into it.
        let into = if drop_up { Some(parent.clone()) } else { drop_into.as_ref().map(|dir| self.path_of(side, dir)) };
        if let (Some(payload), Some(dir), true) = (drag_payload.as_ref().filter(|p| p.from == side), &into, released) {
            egui::DragAndDrop::clear_payload(ui.ctx());
            out.moved = Some((payload.names.clone(), dir.clone()));
        }
        let over = pointer.is_some_and(|p| rect.contains(p));
        // From the Finder: into the folder under the pointer, or this panel's folder.
        if from_os && over {
            if drop_into.is_none() && !drop_up {
                ui.painter().rect_stroke(rect, 6.0, Stroke::new(2.0, theme.accent), egui::StrokeKind::Inside);
            }
            if !os_dropped.is_empty() {
                let target = match (&drop_into, drop_up) {
                    (_, true) => parent.clone(),
                    (Some(dir), false) => self.path_of(side, dir),
                    (None, false) => self.panel(side).path.clone(),
                };
                out.imported = Some((os_dropped.clone(), target));
            }
        }
        // Drop from the other panel: into the folder under the pointer, or this panel's folder.
        if let Some(payload) = drag_payload.as_ref().filter(|p| p.from != side && over) {
            if drop_into.is_none() && !drop_up {
                ui.painter().rect_stroke(rect, 6.0, Stroke::new(2.0, theme.accent), egui::StrokeKind::Inside);
            }
            if released {
                egui::DragAndDrop::clear_payload(ui.ctx());
                let target = if drop_up { Some(parent.clone()) } else { drop_into.map(|dir| self.path_of(side, &dir)) };
                out.dropped = Some((payload.names.clone(), target));
            }
        }
        out.side = Some(side);
        out
    }

    /// ⌘ F: the search of the panel last clicked (its field focused if already open).
    pub fn open_search(&mut self) {
        let side = if self.host.is_none() { Side::Local } else { self.active };
        if side == Side::Remote && !matches!(self.status, Status::Ready) {
            return;
        }
        self.active = side;
        match &mut self.panel(side).search {
            Some(search) => search.focus = true,
            None => self.open_search_on(side),
        }
    }

    fn open_search_on(&mut self, side: Side) {
        let panel = self.panel(side);
        panel.search = Some(Box::new(Search::new(panel.path.clone())));
        self.active = side;
    }

    fn close_search(&mut self, side: Side) {
        if let Some(mut search) = self.panel(side).search.take() {
            search.stop();
            if let (Some(id), Some(conn)) = (search.sftp, &self.conn) {
                conn.cancel(id);
            }
        }
    }

    /// Starts the panels' searches when due, and takes what they found.
    fn drive_searches(&mut self, ctx: &egui::Context, t: &Strings) {
        let hidden = self.show_hidden;
        for side in [Side::Local, Side::Remote] {
            let panel = if side == Side::Local { &mut self.local } else { &mut self.remote };
            let root = panel.path.clone();
            let Some(search) = panel.search.as_deref_mut() else { continue };
            if search.poll() {
                // The server runs no commands: by name through SFTP; the text can't be searched.
                if search.content {
                    search.finish(Err(t.files_search_no_content.to_owned()));
                    continue;
                }
                let (root, pattern) = (search.root.clone(), search.query.trim().to_owned());
                let id = self.next_id;
                self.next_id += 1;
                if let Some(search) = self.panel(side).search.as_deref_mut() {
                    search.sftp = Some(id);
                }
                self.send(Request::Find { id, root, pattern, hidden });
                continue;
            }
            if !search.due(&root, hidden) {
                continue;
            }
            let old = search.sftp.take();
            match side {
                Side::Local => search.start_local(hidden, ctx),
                Side::Remote => match &self.ssh_host {
                    Some(host) => search.start_remote(host, self.askpass.as_ref(), hidden, ctx),
                    None => search.finish(Err(String::new())),
                },
            }
            if let (Some(id), Some(conn)) = (old, &self.conn) {
                conn.cancel(id);
            }
        }
    }

    /// A hit opened: a folder is gone into, a file opened as a double click in a local tab would (at its
    /// line for a search in the text).
    fn open_hit(&mut self, side: Side, hit: Hit, t: &Strings) {
        if hit.is_dir {
            self.close_search(side);
            self.open_dir(side, hit.path);
            return;
        }
        let name = Self::name_of(side, &hit.path);
        if viewable(&name) {
            // Previewed among its folder's images, once listed.
            self.reveal_hit(side, &hit);
            return;
        }
        if side == Side::Local && crate::openwith::is_binary(std::path::Path::new(&hit.path)) {
            crate::openwith::open(std::path::Path::new(&hit.path));
            return;
        }
        let size = if side == Side::Local { std::fs::metadata(&hit.path).map_or(0, |m| m.len()) } else { 0 };
        if size > sftp::MAX_EDIT {
            self.viewer = Some(Box::new(Viewer::new(false, hit.path.clone(), name, size)));
            return;
        }
        let mut editor = Box::new(Editor::opening(side == Side::Remote, hit.path.clone(), name));
        if let Some((line, _)) = &hit.line {
            let query = self.panel(side).search.as_ref().map(|s| s.query.trim().to_owned());
            editor.reveal_once_loaded(*line, query);
        }
        match side {
            Side::Local => editor.loaded(read_local_file(&hit.path, t), t),
            Side::Remote => self.send(Request::ReadFile(hit.path.clone())),
        }
        self.editor = Some(editor);
    }

    /// A hit shown in its folder, selected; the search closes.
    fn reveal_hit(&mut self, side: Side, hit: &Hit) {
        let dir = Self::parent_of(side, &hit.path);
        let name = Self::name_of(side, &hit.path);
        self.close_search(side);
        self.open_dir(side, dir.clone());
        let panel = self.panel(side);
        if panel.path == dir && panel.entries.iter().any(|e| e.name == name) {
            panel.selected = HashSet::from([name.clone()]);
            panel.anchor = Some(name);
        } else {
            panel.arriving(&dir, [name]);
        }
    }

    fn apply(&mut self, out: PanelOut, t: &Strings) {
        let Some(side) = out.side else { return };
        if out.focus {
            self.active = side;
        }
        if out.search_toggle {
            if self.panel(side).search.is_some() {
                self.close_search(side);
            } else {
                self.open_search_on(side);
            }
        }
        if let Some(hit) = out.found_open {
            self.open_hit(side, hit, t);
        }
        if let Some(hit) = out.found_reveal {
            self.reveal_hit(side, &hit);
        }
        if let Some(path) = out.go.filter(|p| !p.is_empty()) {
            self.open_dir(side, path);
        }
        if out.home {
            let home = match side {
                Side::Local => directories::BaseDirs::new().map(|d| d.home_dir().display().to_string()),
                Side::Remote => None,
            };
            if let Some(home) = home.or_else(|| self.home.clone()) {
                self.open_dir(side, home);
            }
        }
        if out.refresh {
            match side {
                Side::Local => self.read_local(),
                Side::Remote => self.list_remote(),
            }
        }
        if let Some(names) = out.transfer {
            self.transfer(side, names, None);
        }
        if let Some(dirs) = out.sizes {
            self.count_sizes(side, &dirs, out.ctx.clone());
        }
        if let Some((names, dir)) = out.moved {
            self.move_into(side, &names, &dir);
        }
        if let Some((names, target)) = out.dropped {
            let from = if side == Side::Local { Side::Remote } else { Side::Local };
            self.transfer(from, names, target);
        }
        if let Some(dialog) = out.dialog {
            self.dialog = Some(dialog);
        }
        if let Some(names) = out.compress {
            self.compress(side, names, t);
        }
        if let Some(names) = out.extract {
            self.extract(side, names, t);
        }
        if let Some((paths, dir)) = out.imported {
            self.import(side, paths, dir, t);
        }
        if let Some(names) = out.duplicate {
            self.duplicate(side, &names, t);
        }
        if let Some(name) = out.view {
            self.view(side, &name);
        }
        if let Some(name) = out.edit {
            self.edit(side, &name, t);
        }
        if let Some((name, how)) = out.open {
            self.open_with(side, &name, how);
        }
    }

    /// Delete / F2 / Enter / Cmd+A on the active panel, when no text field has the keyboard.
    fn keyboard(&mut self, ui: &Ui, t: &Strings) {
        // Not while typing, nor through a window opened over the file manager (settings, questions...).
        if ui.ctx().egui_wants_keyboard_input() || self.dialog.is_some() || ui.ctx().memory(|m| m.top_modal_layer().is_some()) {
            return;
        }
        let side = self.active;
        let (delete, rename, enter, all, space) = ui.input_mut(|i| {
            let delete = i.consume_key(Modifiers::NONE, Key::Delete) || i.consume_key(Modifiers::COMMAND, Key::Backspace);
            (delete, i.consume_key(Modifiers::NONE, Key::F2), i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::COMMAND, Key::A), i.key_pressed(Key::Space))
        });
        let selection = self.panel(side).selection();
        // Space: the image's preview, as Quick Look does.
        if space && selection.len() == 1 && viewable(&selection[0]) && (side == Side::Local || matches!(self.status, Status::Ready)) {
            ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space));
            self.preview(side, &selection[0].clone());
        }
        if delete && !selection.is_empty() {
            self.dialog = Some(Dialog::Delete { side, names: selection.clone() });
        }
        if rename && selection.len() == 1 {
            self.dialog = Some(Dialog::Rename { side, from: selection[0].clone(), text: selection[0].clone(), fresh: true });
        }
        if enter && selection.len() == 1 {
            let is_dir = self.panel(side).entries.iter().any(|e| e.name == selection[0] && e.is_dir);
            if is_dir {
                let path = self.path_of(side, &selection[0]);
                self.open_dir(side, path);
            } else if side == Side::Local || matches!(self.status, Status::Ready) {
                self.edit(side, &selection[0].clone(), t);
            }
        }
        if all {
            let show_hidden = self.show_hidden;
            let panel = self.panel(side);
            panel.ensure_order(show_hidden);
            panel.selected = panel.ordered_names().into_iter().collect();
        }
    }

    fn queue_ui(&mut self, ui: &mut Ui, rect: Rect, theme: &Theme, t: &Strings) {
        ui.painter().rect_filled(rect, 0.0, theme.chrome_bg);
        ui.painter().hline(rect.x_range(), rect.min.y, Stroke::new(1.0, theme.tab_hover));
        let mut cancel = None;
        let mut clear = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(10.0, 6.0))).layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(t.files_transfers.to_uppercase()).size(11.0).strong().color(theme.text_muted));
                if let Some(e) = &self.error {
                    ui.add_space(12.0);
                    ui.add(egui::Label::new(egui::RichText::new(format!("⚠ {e}")).size(12.0).color(theme.ansi[1])).truncate());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let finished = self.transfers.iter().any(|t| matches!(t.state, TransferState::Done(_) | TransferState::Failed(_)));
                    if ui.add_enabled(finished || self.error.is_some(), egui::Button::new(egui::RichText::new(t.files_clear).size(12.0))).clicked() {
                        clear = true;
                    }
                });
            });
            if self.transfers.is_empty() {
                ui.label(egui::RichText::new(t.files_no_transfer).size(12.0).color(theme.text_muted));
            }
            // Only the lines on screen are laid out (hundreds of files can be queued).
            egui::ScrollArea::vertical().id_salt("files-queue").auto_shrink(false).stick_to_bottom(true).show_rows(ui, 22.0, self.transfers.len(), |ui, range| {
                for tr in &self.transfers[range] {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(tr.kind.icon()).size(14.0).color(theme.accent));
                        ui.add_sized(Vec2::new(200.0, 18.0), egui::Label::new(egui::RichText::new(&tr.label).size(12.5)).truncate());
                        let fraction = if tr.total > 0 { tr.done as f32 / tr.total as f32 } else { 0.0 };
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
                        // Nothing counted yet (the folders are being gone through), or nothing to count.
                        let unknown = tr.state == TransferState::Running && tr.total == 0 && !doing.is_empty();
                        let text = match &tr.state {
                            TransferState::Queued => t.files_queued.to_owned(),
                            TransferState::Running if unknown => doing.to_owned(),
                            TransferState::Running if tr.kind.items() => format!("{doing}  {}", t.files_items_progress.replace("{done}", &tr.done.to_string()).replace("{n}", &tr.total.to_string())),
                            TransferState::Running => {
                                // The recent speed once known (the average before), and the time left at it.
                                let speed = if tr.rate > 0.0 { tr.rate } else { tr.done as f64 / secs };
                                let left = (speed > 0.0 && tr.total > tr.done && secs > 1.0).then(|| (tr.total - tr.done) as f64 / speed);
                                let eta = left.map(|l| format!("  ·  {}", t.files_eta.replace("{t}", &duration_text(l)))).unwrap_or_default();
                                let doing = if doing.is_empty() { String::new() } else { format!("{doing}  ") };
                                format!("{doing}{} / {}  ·  {}/s{eta}", format_size(tr.done, t), format_size(tr.total, t), format_size(speed as u64, t))
                            }
                            TransferState::Done(skipped) => {
                                let took = tr.took.map(|d| format!("  ·  {}", t.files_took.replace("{t}", &duration_text(d.as_secs_f64())))).unwrap_or_default();
                                let skipped = if *skipped == 0 { String::new() } else { format!("  ·  {}", t.files_skipped.replace("{n}", &skipped.to_string())) };
                                let amount = match tr.kind {
                                    Kind::Download | Kind::Upload | Kind::Copy => Some(format_size(tr.total, t)),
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
                            TransferState::Failed(_) => theme.ansi[1],
                            TransferState::Done(_) => theme.ansi[2],
                            _ => theme.accent,
                        };
                        let bar_w = (ui.available_width() - 40.0).max(80.0);
                        let bar = egui::ProgressBar::new(if matches!(tr.state, TransferState::Done(_)) { 1.0 } else { fraction }).text(egui::RichText::new(text).size(11.5)).fill(color.gamma_multiply(0.6)).desired_width(bar_w).animate(unknown);
                        // A failure in full (the bar cuts it).
                        let hover = if let TransferState::Failed(e) = &tr.state { e } else { &tr.current };
                        ui.add(bar).on_hover_text(hover);
                        // Work on this computer's threads can't be stopped, nor a move (mostly instant renames).
                        let stoppable = !matches!(tr.kind, Kind::Zip | Kind::Unzip | Kind::Move) && !self.jobs.iter().any(|(id, ..)| *id == tr.id);
                        if stoppable && matches!(tr.state, TransferState::Queued | TransferState::Running) && ui.small_button("✕").on_hover_text(t.cancel).clicked() {
                            cancel = Some(tr.id);
                        }
                    });
                }
            });
        });
        if let Some(id) = cancel {
            if let Some(conn) = &self.conn {
                conn.cancel(id);
            }
            // A queued one is cancelled at once (a running one stops within a moment).
            if let Some(tr) = self.transfers.iter_mut().find(|t| t.id == id && t.state == TransferState::Queued) {
                tr.state = TransferState::Failed("cancelled".into());
            }
        }
        if clear {
            self.transfers.retain(|t| matches!(t.state, TransferState::Queued | TransferState::Running));
            self.error = None;
        }
    }

    fn dialog_ui(&mut self, ctx: &egui::Context, theme: &Theme, t: &Strings) {
        // A folder renamed: all of its name picked (no extension).
        let rename_dir = match &self.dialog {
            Some(Dialog::Rename { side, from, .. }) => {
                let panel = if *side == Side::Local { &self.local } else { &self.remote };
                panel.entries.iter().any(|e| &e.name == from && e.is_dir)
            }
            _ => false,
        };
        let dialog_kind = self.dialog.as_ref().map(|d| matches!(d, Dialog::Rename { .. }));
        let move_dir = match &self.dialog {
            Some(Dialog::Move { side, dir, .. }) => Some((*side, dir.clone())),
            _ => None,
        };
        let folders = move_dir.and_then(|(side, dir)| self.subfolders(side, &dir));
        let home = self.home.clone();
        let Some(dialog) = &mut self.dialog else { return };
        let mut outcome: Option<Outcome> = None;
        let frame = Frame::popup(&ctx.global_style()).inner_margin(20.0).fill(theme.chrome_bg);
        let modal = egui::Modal::new(egui::Id::new("files-dialog")).frame(frame).show(ctx, |ui| {
            ui.set_width(420.0);
            let title = |ui: &mut Ui, text: &str| {
                ui.label(egui::RichText::new(text).size(16.0).strong());
                ui.add_space(6.0);
            };
            let list = |ui: &mut Ui, names: &[String]| {
                for name in names.iter().take(8) {
                    ui.label(egui::RichText::new(format!("•  {name}")).monospace().size(12.5));
                }
                if names.len() > 8 {
                    ui.label(format!("…  +{}", names.len() - 8));
                }
            };
            if let Some(heading) = match dialog {
                Dialog::Rename { .. } => Some(t.rename),
                Dialog::Mkdir { .. } => Some(t.files_new_folder),
                Dialog::NewFile { .. } => Some(t.files_new_file),
                _ => None,
            } {
                title(ui, heading);
            }
            match dialog {
                Dialog::Rename { text, fresh, .. } | Dialog::Mkdir { text, fresh, .. } | Dialog::NewFile { text, fresh, .. } => {
                    let renaming = matches!(dialog_kind, Some(true));
                    let out = egui::TextEdit::singleline(text).desired_width(f32::INFINITY).margin(Vec2::new(6.0, 5.0)).show(ui);
                    let edit = out.response;
                    if *fresh {
                        edit.request_focus();
                        // Renaming: the name picked, not its extension (typing replaces the name only).
                        if renaming {
                            let stem = match text.rsplit_once('.') {
                                Some((stem, _)) if !stem.is_empty() && !rename_dir => stem.chars().count(),
                                _ => text.chars().count(),
                            };
                            let mut state = out.state;
                            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(stem))));
                            state.store(ui.ctx(), edit.id);
                        }
                        *fresh = false;
                    }
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        outcome = Some(Outcome::Confirm);
                    }
                }
                Dialog::Move { side, from, dir, text, copy } => {
                    let side = *side;
                    title(ui, &if *copy { t.files_copy_title } else { t.files_move_title }.replace("{n}", &from.len().to_string()));
                    let names: Vec<String> = from.iter().map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p).to_owned()).collect();
                    list(ui, &names);
                    ui.add_space(10.0);
                    let mut go = None;
                    ui.horizontal(|ui| {
                        if ui.button("↑").on_hover_text(t.files_parent).clicked() {
                            go = Some(FileManager::parent_of(side, dir));
                        }
                        let edit = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY).margin(Vec2::new(6.0, 5.0)));
                        if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            let typed = text.trim();
                            let typed = match (side, typed.strip_prefix('~')) {
                                (Side::Local, Some(rest)) => directories::BaseDirs::new().map(|d| format!("{}{rest}", d.home_dir().display())),
                                (Side::Remote, Some("")) => home.clone(),
                                (Side::Remote, Some(rest)) if rest.starts_with('/') => home.as_deref().map(|h| sftp::join(h, rest.trim_start_matches('/'))),
                                _ => Some(typed.to_owned()),
                            };
                            go = typed.filter(|p| !p.is_empty() && (side == Side::Remote || std::path::Path::new(p).is_dir()));
                        }
                    });
                    ui.add_space(4.0);
                    Frame::new().stroke(Stroke::new(1.0, theme.tab_hover)).corner_radius(6.0).inner_margin(4.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::vertical().max_height(260.0).min_scrolled_height(260.0).auto_shrink([false, false]).show(ui, |ui| {
                            match &folders {
                                None => {
                                    ui.spinner();
                                }
                                Some(folders) if folders.is_empty() => {
                                    ui.label(egui::RichText::new(t.files_move_empty).size(12.5).color(theme.text_muted));
                                }
                                Some(folders) => {
                                    for name in folders {
                                        let path = match side {
                                            Side::Local => std::path::Path::new(dir.as_str()).join(name).display().to_string(),
                                            Side::Remote => sftp::join(dir, name),
                                        };
                                        // Not into one of the items moved.
                                        let moved = from.contains(&path);
                                        let row = egui::Button::new(format!("📁  {name}")).frame(false).min_size(Vec2::new(ui.available_width(), 24.0));
                                        if ui.add_enabled(!moved, row).clicked() {
                                            go = Some(path);
                                        }
                                    }
                                }
                            }
                        });
                    });
                    if let Some(path) = go {
                        *text = path.clone();
                        *dir = path;
                    }
                }
                Dialog::Delete { names, .. } => {
                    title(ui, &t.files_delete_title.replace("{n}", &names.len().to_string()));
                    list(ui, names);
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(t.files_delete_body).size(12.5).color(theme.text_muted));
                }
                Dialog::PromiseConflict(ask) => {
                    title(ui, &t.files_conflict_title.replace("{n}", "1"));
                    list(ui, &[ask.name().to_owned()]);
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(ask.dir.display().to_string()).size(12.0).color(theme.text_muted));
                }
                Dialog::Chmod { edit, .. } => {
                    title(ui, t.files_permissions.trim_end_matches('…'));
                    perm_ui(ui, edit, theme, t);
                }
                Dialog::Conflict { existing, .. } | Dialog::MoveConflict { existing, .. } | Dialog::CopyConflict { existing, .. } | Dialog::ImportConflict { existing, .. } => {
                    title(ui, &t.files_conflict_title.replace("{n}", &existing.len().to_string()));
                    list(ui, existing);
                    if matches!(dialog, Dialog::CopyConflict { .. }) {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(t.files_copy_merge_hint).size(12.0).color(theme.text_muted));
                    }
                    if matches!(dialog, Dialog::MoveConflict { .. }) {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(t.files_merge_hint).size(12.0).color(theme.text_muted));
                    }
                    ui.add_space(8.0);
                    ui.checkbox(&mut self.remember_choice, t.files_remember_choice);
                }
            }
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let button = |text: &str, fill: Option<Color32>| {
                    let label = egui::RichText::new(text).size(13.5);
                    let label = if fill.is_some() { label.color(theme.bg) } else { label };
                    let b = egui::Button::new(label).corner_radius(6.0).min_size(Vec2::new(96.0, 30.0));
                    match fill {
                        Some(fill) => b.fill(fill),
                        None => b,
                    }
                };
                match dialog {
                    Dialog::Conflict { .. } | Dialog::MoveConflict { .. } | Dialog::CopyConflict { .. } | Dialog::ImportConflict { .. } => {
                        if ui.add(button(t.files_overwrite, Some(theme.accent))).clicked() {
                            outcome = Some(Outcome::Confirm);
                        }
                        if ui.add(button(t.files_skip, None)).on_hover_text(t.files_skip_hint).clicked() {
                            outcome = Some(Outcome::Skip);
                        }
                    }
                    Dialog::PromiseConflict(_) => {
                        if ui.add(button(t.files_overwrite, Some(theme.accent))).clicked() {
                            outcome = Some(Outcome::Confirm);
                        }
                        if ui.add(button(t.files_keep_both, None)).on_hover_text(t.files_keep_both_hint).clicked() {
                            outcome = Some(Outcome::Skip);
                        }
                    }
                    Dialog::Move { side, from, dir, copy, .. } => {
                        // Not where they are already, nor into one of them.
                        let sep = if *side == Side::Local { std::path::MAIN_SEPARATOR } else { '/' };
                        let inside = |p: &String| dir == p || dir.starts_with(&format!("{}{sep}", p.trim_end_matches(sep)));
                        let here = from.iter().all(|p| FileManager::parent_of(*side, p) == *dir);
                        let enabled = !here && !from.iter().any(inside);
                        if ui.add_enabled(enabled, button(if *copy { t.files_copy_here } else { t.files_move_here }, Some(theme.accent))).clicked() {
                            outcome = Some(Outcome::Confirm);
                        }
                    }
                    Dialog::Delete { .. } => {
                        if ui.add(button(t.delete, Some(theme.ansi[1]))).clicked() {
                            outcome = Some(Outcome::Confirm);
                        }
                    }
                    _ => {
                        if ui.add(button(t.confirm, Some(theme.accent))).clicked() {
                            outcome = Some(Outcome::Confirm);
                        }
                    }
                }
                if ui.add(button(t.cancel, None)).clicked() {
                    outcome = Some(Outcome::Cancel);
                }
            });
        });
        if modal.should_close() {
            outcome.get_or_insert(Outcome::Cancel);
        }
        let Some(outcome) = outcome else { return };
        let Some(dialog) = self.dialog.take() else { return };
        match (dialog, outcome) {
            (Dialog::PromiseConflict(ask), Outcome::Cancel) => {
                let _ = ask.done.send(Err("cancelled".into()));
            }
            (Dialog::PromiseConflict(ask), outcome) => {
                self.download_promise(ask, if outcome == Outcome::Confirm { PromiseChoice::Replace } else { PromiseChoice::KeepBoth });
            }
            (_, Outcome::Cancel) => {}
            (Dialog::Rename { side, from, text, .. }, _) => {
                let to = text.trim();
                if to != from && valid_new_name(to) {
                    // Never silently replace another file.
                    if self.panel(side).entries.iter().any(|e| e.name == to) {
                        self.error = Some(t.files_exists.replace("{name}", to));
                    } else {
                        self.rename(side, &from, to);
                        if let Some(view) = self.image.as_mut().filter(|v| v.remote == (side == Side::Remote)) {
                            view.renamed(&from, to);
                        }
                    }
                }
            }
            (Dialog::Mkdir { side, text, .. }, _) => {
                let name = text.trim();
                if valid_new_name(name) {
                    self.mkdir(side, name);
                }
            }
            (Dialog::NewFile { side, text, .. }, _) => {
                let name = text.trim();
                if valid_new_name(name) {
                    if self.panel(side).entries.iter().any(|e| e.name == name) {
                        self.error = Some(t.files_exists.replace("{name}", name));
                    } else {
                        self.new_file(side, name, t);
                    }
                }
            }
            (Dialog::Delete { side, names }, _) => {
                self.delete(side, &names, t);
                if self.image.as_mut().is_some_and(|v| v.remote == (side == Side::Remote) && !v.removed(&names)) {
                    self.image = None;
                }
            }
            (Dialog::Move { side, from, dir, copy: true, .. }, _) => self.copy_into(side, from, &dir, t),
            (Dialog::Move { side, from, dir, .. }, _) => self.move_paths(side, from, &dir),
            (Dialog::Chmod { side, edit }, _) if edit.invalid => {
                // Not applied: keep the dialog open with what was typed.
                self.dialog = Some(Dialog::Chmod { side, edit });
            }
            (Dialog::Chmod { side: Side::Remote, edit }, _) => {
                let paths: Vec<String> = edit.names.iter().map(|n| sftp::join(&self.remote.path, n)).collect();
                let id = self.start_op(Kind::Chmod, &paths);
                self.send(Request::Chmod { id, paths, change: edit.change(), recursive: edit.recursive, scope: edit.scope });
            }
            #[cfg(unix)]
            (Dialog::Chmod { side: Side::Local, edit }, _) => {
                let paths: Vec<std::path::PathBuf> = edit.names.iter().map(|n| std::path::Path::new(&self.local.path).join(n)).collect();
                let (change, recursive, scope) = (edit.change(), edit.recursive, edit.scope);
                self.local_op(Kind::Chmod, &edit.names, move || super::perms::chmod_local(&paths, change, recursive, scope));
            }
            #[cfg(not(unix))]
            (Dialog::Chmod { .. }, _) => {}
            (Dialog::Conflict { from, names, target, .. }, outcome) => {
                self.remember(outcome);
                self.start_transfer(from, names, target, outcome == Outcome::Confirm);
            }
            (Dialog::MoveConflict { side, from, dir, .. }, outcome) => {
                self.remember(outcome);
                self.move_now(side, from, dir, outcome == Outcome::Confirm);
            }
            (Dialog::CopyConflict { side, pairs, existing }, outcome) => {
                self.remember(outcome);
                self.copy_now(side, pairs, &existing, outcome == Outcome::Confirm, t);
            }
            (Dialog::ImportConflict { side, paths, dir, .. }, outcome) => {
                self.remember(outcome);
                self.import_now(side, paths, dir, outcome == Outcome::Confirm, t);
            }
        }
    }
}

impl FileManager {
    /// Keeps the answer for the session, if asked to.
    fn remember(&mut self, outcome: Outcome) {
        if std::mem::take(&mut self.remember_choice) {
            CONFLICT_CHOICE.store(if outcome == Outcome::Confirm { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// Where a promised item goes when its name is taken.
#[derive(Clone, Copy, PartialEq)]
enum PromiseChoice {
    Replace,
    KeepBoth,
}

#[derive(Clone, Copy, PartialEq)]
enum Outcome {
    Confirm,
    /// Conflict: transfer, but keep the existing files.
    Skip,
    Cancel,
}

impl App {
    /// Shows the file manager of SSH tab `index` (connecting it the first time), or its terminal again.
    pub(super) fn toggle_files(&mut self, index: usize, show: bool) {
        let Some(tab) = self.tabs.get_mut(index) else { return };
        // A local terminal: this computer's files, where the terminal is.
        if tab.ssh.is_none() {
            let dir = tab.panes.get(&tab.focused).and_then(Terminal::cwd).map(|d| d.display().to_string());
            tab.show_files = show;
            if show {
                match &mut tab.files {
                    Some(fm) => fm.follow_local(dir),
                    None => {
                        let home = directories::BaseDirs::new().map(|d| d.home_dir().display().to_string()).unwrap_or_else(|| "/".into());
                        let mut fm = Box::new(FileManager::local(&dir.unwrap_or(home)));
                        fm.ctx = Some(self.ctx.clone());
                        tab.files = Some(fm);
                    }
                }
            } else {
                self.focus_terminal = true;
            }
            return;
        }
        let Some(host) = self.tabs.get(index).and_then(|t| t.ssh).and_then(|id| self.config.ssh.iter().find(|h| h.id == id)).cloned() else { return };
        let ctx = self.ctx.clone();
        let askpass = self.askpass.clone();
        let tab = &mut self.tabs[index];
        tab.show_files = show;
        if show && tab.files.is_none() {
            let mut fm = Box::new(FileManager::new(&host));
            fm.connect(&ctx, &host, &askpass);
            tab.files = Some(fm);
        }
        // The server side opens where the terminal is (when its shell tells).
        if show {
            let dir = tab.panes.get(&tab.focused).and_then(Terminal::reported_cwd);
            if let Some(fm) = &mut tab.files {
                fm.follow_terminal(dir);
            }
        }
        if !show {
            self.focus_terminal = true;
        }
    }

    /// A file manager in a window of its own, opened where pane `pane` of tab `index` is: this computer's
    /// files, or its server's.
    pub(super) fn files_window(&mut self, index: usize, pane: PaneId) {
        let Some(tab) = self.tabs.get(index) else { return };
        let term = tab.panes.get(&pane);
        let window = match tab.ssh.and_then(|id| self.config.ssh.iter().find(|h| h.id == id)).cloned() {
            None => {
                let home = directories::BaseDirs::new().map(|d| d.home_dir().display().to_string()).unwrap_or_else(|| "/".into());
                let dir = term.and_then(Terminal::cwd).map(|d| d.display().to_string()).unwrap_or(home);
                let name = Path::new(&dir).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dir.clone());
                let mut fm = Box::new(FileManager::local(&dir));
                fm.ctx = Some(self.ctx.clone());
                super::ToolWindow::new(name, super::Tool::Files(fm, None))
            }
            Some(host) => {
                let mut fm = Box::new(FileManager::new(&host));
                fm.connect(&self.ctx, &host, &self.askpass);
                fm.follow_terminal(term.and_then(Terminal::reported_cwd));
                super::ToolWindow::new(host.name.clone(), super::Tool::Files(fm, Some(host.id)))
            }
        };
        self.tool_windows.push(window);
    }

    /// Lets every file manager handle its events (transfers go on in background tabs and windows), and
    /// remembers each host's folders.
    pub(super) fn poll_files(&mut self) {
        let t = self.t();
        let in_tabs = self.tabs.iter_mut().filter_map(|tab| tab.files.as_deref_mut());
        let in_windows = self.tool_windows.iter_mut().map(|w| match &mut w.tool {
            super::Tool::Files(fm, _) => &mut **fm,
        });
        for fm in in_tabs.chain(in_windows) {
            fm.poll(t);
            let (local, remote) = fm.folders();
            if let Some(host) = self.config.ssh.iter_mut().find(|h| Some(h.id) == fm.host) {
                if host.sftp_local.as_deref() != Some(&local) {
                    host.sftp_local = Some(local);
                }
                if remote.is_some() && host.sftp_remote != remote {
                    host.sftp_remote = remote;
                }
            }
        }
    }

    /// The active tab's file manager, filling `rect`.
    pub(super) fn files_view(&mut self, ui: &mut Ui, rect: Rect) {
        let t = self.t();
        let index = self.active;
        let Some(tab) = self.tabs.get_mut(index) else { return };
        let host_name = tab.title().to_owned();
        let Some(fm) = &mut tab.files else { return };
        match fm.ui(ui, rect, &self.theme, t, &host_name) {
            FilesAction::None => {}
            FilesAction::ShowTerminal => self.toggle_files(index, false),
            FilesAction::Reconnect => {
                if let Some(host) = self.config.ssh.iter().find(|h| Some(h.id) == self.tabs[index].ssh).cloned() {
                    let askpass = self.askpass.clone();
                    if let Some(fm) = &mut self.tabs[index].files {
                        fm.connect(&self.ctx, &host, &askpass);
                    }
                }
            }
        }
    }

    /// A question from an ssh without terminal (SFTP): password or new host key, answered here.
    pub(super) fn ssh_prompt_window(&mut self, ctx: &egui::Context) {
        if self.ssh_prompt.is_none() {
            self.ssh_prompt = self.ssh_prompts.try_recv().ok().map(|p| (p, String::new()));
        }
        let Some((prompt, answer)) = &mut self.ssh_prompt else { return };
        let t = self.config.settings.language.strings();
        let mut done: Option<Option<String>> = None;
        let yes_no = !prompt.secret;
        let frame = Frame::popup(&ctx.global_style()).inner_margin(20.0).fill(self.theme.chrome_bg);
        // A new host's key: its fingerprint, trusted or not.
        if let Some((fingerprint, kind)) = crate::askpass::is_host_key_prompt(&prompt.text).then(|| crate::askpass::host_key_fingerprint(&prompt.text)).flatten() {
            let theme = &self.theme;
            let modal = egui::Modal::new(egui::Id::new("ssh-hostkey")).frame(frame).show(ctx, |ui| {
                ui.set_width(480.0);
                ui.label(egui::RichText::new(t.ssh_hostkey_title.replace("{host}", &prompt.host)).size(16.0).strong());
                ui.add_space(8.0);
                ui.add(egui::Label::new(egui::RichText::new(t.ssh_hostkey_text).size(13.0).color(theme.text_muted)).wrap());
                ui.add_space(12.0);
                Frame::NONE.fill(theme.bg).corner_radius(8.0).inner_margin(12.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if !kind.is_empty() {
                        ui.label(egui::RichText::new(kind).size(11.5).strong().color(theme.text_muted));
                    }
                    ui.add(egui::Label::new(egui::RichText::new(&fingerprint).monospace().size(13.0).color(theme.accent)).wrap().selectable(true));
                });
                ui.add_space(6.0);
                egui::CollapsingHeader::new(egui::RichText::new(t.ssh_hostkey_details).size(12.0).color(theme.text_muted)).id_salt("ssh-hostkey-raw").show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(&prompt.text).monospace().size(11.5)).wrap().selectable(true));
                });
                ui.add_space(14.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let trust = egui::Button::new(egui::RichText::new(t.ssh_hostkey_trust).color(theme.bg)).fill(theme.accent).corner_radius(6.0);
                    if ui.add(trust).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                        done = Some(Some("yes".into()));
                    }
                    if ui.button(t.cancel).clicked() {
                        done = Some(Some("no".into()));
                    }
                });
            });
            if modal.should_close() {
                done.get_or_insert(Some("no".into()));
            }
            if let Some(reply) = done {
                if let Some((prompt, _)) = self.ssh_prompt.take() {
                    let _ = prompt.reply.send(reply);
                }
            }
            return;
        }
        let modal = egui::Modal::new(egui::Id::new("ssh-prompt")).frame(frame).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(egui::RichText::new(t.ssh_prompt_title.replace("{host}", &prompt.host)).size(16.0).strong());
            ui.add_space(8.0);
            ui.add(egui::Label::new(egui::RichText::new(&prompt.text).monospace().size(12.5)).wrap());
            ui.add_space(10.0);
            if yes_no {
                ui.horizontal(|ui| {
                    if ui.button(egui::RichText::new("yes").monospace()).clicked() {
                        done = Some(Some("yes".into()));
                    }
                    if ui.button(egui::RichText::new("no").monospace()).clicked() {
                        done = Some(Some("no".into()));
                    }
                });
            } else {
                let edit = ui.add(egui::TextEdit::singleline(answer).password(true).desired_width(f32::INFINITY).margin(Vec2::new(6.0, 5.0)));
                // Focus is taken back every frame, so lost_focus() never fires: check Enter itself.
                edit.request_focus();
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    done = Some(Some(answer.clone()));
                }
            }
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !yes_no && ui.button(t.confirm).clicked() {
                    done = Some(Some(answer.clone()));
                }
                if ui.button(t.cancel).clicked() {
                    done = Some(None);
                }
            });
        });
        if modal.should_close() {
            done.get_or_insert(None);
        }
        if let Some(reply) = done {
            if let Some((prompt, _)) = self.ssh_prompt.take() {
                let _ = prompt.reply.send(reply);
            }
        }
    }
}

/// What a panel reported this frame.
#[derive(Default)]
struct PanelOut {
    side: Option<Side>,
    focus: bool,
    go: Option<String>,
    home: bool,
    refresh: bool,
    transfer: Option<Vec<String>>,
    /// Names dragged from the other panel, and the folder dropped onto (None: this panel's folder).
    dropped: Option<(Vec<String>, Option<String>)>,
    /// Names dragged onto a folder of the same panel (its path): moved into it.
    moved: Option<(Vec<String>, String)>,
    /// Folders whose size to count, and the context to wake once counted.
    sizes: Option<Vec<String>>,
    ctx: Option<egui::Context>,
    dialog: Option<Dialog>,
    /// A file to open in the editor.
    edit: Option<String>,
    /// A file to open with another program.
    open: Option<(String, OpenWith)>,
    duplicate: Option<Vec<String>>,
    view: Option<String>,
    compress: Option<Vec<String>>,
    extract: Option<Vec<String>>,
    /// Files from the Finder, and the folder they were dropped into.
    imported: Option<(Vec<std::path::PathBuf>, String)>,
    /// The search: opened or closed (the 🔍 button).
    search_toggle: bool,
    /// A hit to open (a folder: gone into; a file: in the editor), or to show in its folder.
    found_open: Option<Hit>,
    found_reveal: Option<Hit>,
}

/// A panel's search: the field, what it searches, the hits. Keys while typing: ↑ ↓ pick a hit, Enter
/// opens it (or searches now), Escape closes.
#[allow(clippy::too_many_arguments)]
fn search_ui(ui: &mut Ui, area: Rect, search: &mut Search, side: Side, hidden: bool, active: bool, theme: &Theme, t: &Strings, out: &mut PanelOut) {
    let field_id = egui::Id::new(("files-search", side as u8));
    let mut moved = false;
    let bar = Rect::from_min_size(area.min, Vec2::new(area.width(), 26.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(bar).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
        if ui.small_button("✕").on_hover_text(t.files_search_close).clicked() {
            out.search_toggle = true;
        }
        if ui.checkbox(&mut search.content, egui::RichText::new(t.files_search_content).size(12.5)).changed() {
            search.touch();
            search.focus = true;
        }
        let hint = if search.content { t.files_search_text_hint } else { t.files_search_name_hint };
        let field = ui.add(egui::TextEdit::singleline(&mut search.query).id(field_id).hint_text(hint).font(FontId::proportional(13.0)).desired_width(f32::INFINITY));
        if std::mem::take(&mut search.focus) {
            field.request_focus();
        }
        if field.changed() {
            search.touch();
        }
        if field.has_focus() || field.lost_focus() {
            let (escape, down, up, enter) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Escape), i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::ArrowUp), i.key_pressed(Key::Enter)));
            let count = search.hits.len();
            if escape {
                out.search_toggle = true;
            }
            if down && count > 0 {
                search.selected = Some(search.selected.map_or(0, |s| (s + 1).min(count - 1)));
                moved = true;
            }
            if up && count > 0 {
                search.selected = Some(search.selected.map_or(0, |s| s.saturating_sub(1)));
                moved = true;
            }
            if enter && field.lost_focus() {
                match search.selected.and_then(|i| search.hits.get(i)) {
                    Some(hit) if !search.waiting() => out.found_open = Some(hit.clone()),
                    _ => search.now(),
                }
                search.focus = true;
            }
        }
        if field.clicked() || field.gained_focus() {
            out.focus = true;
        }
    });
    if search.waiting() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
    }

    // Where, and how it went.
    let status = Rect::from_min_size(Pos2::new(area.min.x, bar.max.y + 2.0), Vec2::new(area.width(), 18.0));
    let small = FontId::proportional(11.5);
    let dir = search.root.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().filter(|d| !d.is_empty()).unwrap_or(&search.root);
    let mut place = t.files_search_in.replace("{dir}", dir);
    if !hidden {
        place = format!("{place} · {}", t.files_search_skipped);
    }
    let n = search.hits.len();
    let (state, color) = match &search.state {
        SearchState::Idle => (String::new(), theme.text_muted),
        SearchState::Running => (format!("{}  {}", t.files_search_running, if n > 0 { n.to_string() } else { String::new() }), theme.accent),
        SearchState::Done { full: true } => (t.files_search_full.replace("{n}", &n.to_string()), theme.ansi[3]),
        SearchState::Done { .. } if n == 0 => (t.files_search_none.to_owned(), theme.text_muted),
        SearchState::Done { .. } => (t.files_search_count.replace("{n}", &n.to_string()), theme.text_muted),
        SearchState::Failed(e) => (e.clone(), theme.ansi[1]),
    };
    let right = ui.painter().text(Pos2::new(status.max.x - 2.0, status.center().y), Align2::RIGHT_CENTER, &state, small.clone(), color);
    let mut job = egui::text::LayoutJob::simple_singleline(place, small, theme.text_muted);
    job.wrap = egui::text::TextWrapping::truncate_at_width((right.min.x - status.min.x - 12.0).max(40.0));
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(Pos2::new(status.min.x + 2.0, status.center().y - galley.size().y / 2.0), galley, theme.text_muted);
    if search.running() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
    }

    // The hits.
    let list = Rect::from_min_max(Pos2::new(area.min.x, status.max.y + 4.0), area.max);
    ui.painter().hline(list.x_range(), list.min.y - 2.0, Stroke::new(1.0, theme.tab_hover));
    let row_h = if search.content { 38.0 } else { 22.0 };
    let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list).layout(egui::Layout::top_down(egui::Align::Min)));
    let hits = &search.hits;
    let mut picked = None;
    egui::ScrollArea::vertical().id_salt(("files-search-list", side as u8)).auto_shrink(false).show_rows(&mut list_ui, row_h, hits.len(), |ui, range| {
        for i in range {
            let hit = &hits[i];
            let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
            let selected = search.selected == Some(i);
            if selected && moved {
                ui.scroll_to_rect(row, None);
            }
            let fill = if selected { theme.accent.gamma_multiply(if active { 0.30 } else { 0.18 }) } else if resp.hovered() { theme.tab_hover } else { Color32::TRANSPARENT };
            ui.painter().rect_filled(row, 3.0, fill);
            let top = Pos2::new(row.min.x, row.min.y + 11.0);
            let rel = search.relative(&hit.path);
            let (folder, name) = match rel.rfind(['/', '\\']) {
                Some(cut) => (&rel[..=cut], &rel[cut + 1..]),
                None => ("", rel),
            };
            paint_file_icon(ui.painter(), Rect::from_center_size(Pos2::new(row.min.x + 13.0, top.y), Vec2::splat(15.0)), name, hit.is_dir, false, None, theme);
            let mut job = egui::text::LayoutJob::default();
            job.append(&display_name(name), 0.0, egui::TextFormat::simple(FontId::proportional(13.0), theme.text));
            if !folder.is_empty() {
                job.append(&format!("   {}", display_name(folder.trim_end_matches(['/', '\\']))), 0.0, egui::TextFormat::simple(FontId::proportional(11.5), theme.text_muted));
            }
            job.wrap = egui::text::TextWrapping::truncate_at_width(row.width() - 34.0);
            let galley = ui.painter().layout_job(job);
            ui.painter().galley(Pos2::new(row.min.x + 26.0, top.y - galley.size().y / 2.0), galley, theme.text);
            if let Some((number, line)) = &hit.line {
                let mut job = egui::text::LayoutJob::default();
                job.append(&format!("{number}  "), 0.0, egui::TextFormat::simple(FontId::monospace(11.0), theme.accent.gamma_multiply(0.9)));
                job.append(line, 0.0, egui::TextFormat::simple(FontId::monospace(11.5), theme.text_muted));
                job.wrap = egui::text::TextWrapping::truncate_at_width(row.width() - 34.0);
                let galley = ui.painter().layout_job(job);
                ui.painter().galley(Pos2::new(row.min.x + 26.0, row.min.y + 27.0 - galley.size().y / 2.0), galley, theme.text);
            }
            let resp = resp.on_hover_text(&hit.path);
            if resp.clicked() || resp.secondary_clicked() {
                picked = Some(i);
            }
            if resp.double_clicked() {
                out.found_open = Some(hit.clone());
            }
            resp.context_menu(|ui| {
                ui.set_min_width(200.0);
                if ui.button(t.open).clicked() {
                    out.found_open = Some(hit.clone());
                    ui.close();
                }
                if ui.button(t.files_search_reveal).clicked() {
                    out.found_reveal = Some(hit.clone());
                    ui.close();
                }
                if ui.button(t.files_copy_path).clicked() {
                    ui.ctx().copy_text(hit.path.clone());
                    ui.close();
                }
                if side == Side::Local && ui.button(t.open_location).clicked() {
                    config::reveal(std::path::Path::new(&hit.path));
                    ui.close();
                }
            });
        }
    });
    if let Some(i) = picked {
        search.selected = Some(i);
        out.focus = true;
    }
}

/// Column positions of a panel of `width`: narrow panels drop the date, then the permissions.
struct Columns {
    name: f32,
    size_x: f32,
    size: f32,
    date_x: f32,
    date: f32,
    mode_x: f32,
    mode: f32,
}

impl Columns {
    fn new(width: f32, with_mode: bool) -> Self {
        let size = 80.0;
        let date = if width > 360.0 { 125.0 } else { 0.0 };
        let mode = if with_mode && width > 460.0 { 90.0 } else { 0.0 };
        let name = (width - size - date - mode).max(80.0);
        Self { name, size_x: name, size, date_x: name + size, date, mode_x: name + size + date, mode }
    }
}

/// Single quotes for sh.
pub(super) fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Copies each `from` to its `to` on the server with cp (links copied as links, modes and dates kept).
/// What exists there: replaced if `replace` (a folder merged with a folder), else an error.
fn copy_script(pairs: &[(String, String)], replace: bool) -> String {
    pairs
        .iter()
        .map(|(from, to)| {
            let (from, to) = (sh_quote(from), sh_quote(to));
            let there = if replace {
                format!("if [ -d {from} ] && [ ! -L {from} ] && [ -d {to} ] && [ ! -L {to} ]; then cp -Rp -- {from}/. {to}/ || exit 1; continue; fi\nrm -rf -- {to} || exit 1")
            } else {
                format!("printf '%s already exists\\n' {to} >&2; exit 1")
            };
            // In a loop of one, for "continue".
            format!("for _ in 1; do\nif [ -e {to} ] || [ -L {to} ]; then\n{there}\nfi\ncp -Rp -- {from} {to} || exit 1\ndone")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Deletes `paths` on the server with rm; None for a path that isn't plainly inside a folder ("/", "..").
fn remove_script(paths: &[String]) -> Option<String> {
    let plain = |p: &String| p.starts_with('/') && p.split('/').skip(1).all(|part| !part.is_empty() && part != "." && part != "..");
    paths.iter().all(plain).then(|| format!("rm -rf -- {}", paths.iter().map(|p| sh_quote(p)).collect::<Vec<_>>().join(" ")))
}

/// The sh script making `out` from `names` in `dir`, on the server: Info-ZIP's zip if there, else
/// Python's zipfile; neither: exit 127 with RONNIE_NO_ZIP.
/// Runs `script` with sh on the server and waits for it. Err(NO_SHELL) if no shell ran it (an account
/// limited to SFTP).
fn exec_script(host: &SshHost, askpass: Option<&crate::askpass::Server>, script: &str) -> Result<std::process::Output, String> {
    // Printed first: missing, no shell ran the script.
    let launch = host.exec_command(&format!("sh -c {}", sh_quote(&format!("echo {SHELL_MARK}\n{script}"))));
    let mut cmd = std::process::Command::new(&launch.program);
    cmd.args(&launch.args).envs(launch.env.iter().cloned()).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let child = cmd.spawn().map_err(|e| format!("ssh : {e}"))?;
    if let Some(askpass) = askpass {
        askpass.allow_interactive(child.id(), host);
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !String::from_utf8_lossy(&output.stdout).contains(SHELL_MARK) {
        return Err(NO_SHELL.to_owned());
    }
    Ok(output)
}

/// Prints the total size of the files under folder `path` (links not followed, as the SFTP count does);
/// fails without a find that knows -printf (BusyBox), for the SFTP count to take over.
fn size_script(path: &str) -> String {
    let q = sh_quote(&format!("{}/", path.trim_end_matches('/')));
    format!("find {q} -maxdepth 0 -printf '' >/dev/null 2>&1 || exit 3\nfind {q} ! -type d ! -type l -printf '%s\\n' 2>/dev/null | awk '{{ s += $1 }} END {{ print s + 0 }}'")
}

fn zip_script(dir: &str, names: &[String], out: &str) -> String {
    // "./" first: a name starting with "-" is not an option.
    let items: Vec<String> = names.iter().map(|n| sh_quote(&format!("./{n}"))).collect();
    let (items, out_q) = (items.join(" "), sh_quote(out));
    format!(
        "cd {} || exit 1\n[ -e {out_q} ] && {{ echo \"{out} exists\" >&2; exit 1; }}\n( : > {out_q} ) 2>/dev/null && rm -f {out_q} || {{ echo RONNIE_READ_ONLY >&2; exit 126; }}\nif command -v zip >/dev/null 2>&1; then zip -rqy {out_q} {items}\nelif command -v python3 >/dev/null 2>&1; then python3 -m zipfile -c {out_q} {items}\nelse echo RONNIE_NO_ZIP >&2; exit 127; fi",
        sh_quote(dir)
    )
}

/// A zip archive, by its name.
pub(super) fn is_zip(name: &str) -> bool {
    name.len() > 4 && name.is_char_boundary(name.len() - 4) && name[name.len() - 4..].eq_ignore_ascii_case(".zip")
}

/// Extracts `name` of `dir` into a temporary folder, then keeps its only item if its name is free in
/// `dir`, or else the folder, as `out`. With `unzip` (or Python's zipfile), which keep it inside.
fn unzip_script(dir: &str, name: &str, out: &str) -> String {
    let (zip_q, out_q) = (sh_quote(&format!("./{name}")), sh_quote(out));
    format!(
        "cd {} || exit 1\nt=.ronnie-unzip-$$\nmkdir \"$t\" || exit 1\n\
         if command -v unzip >/dev/null 2>&1; then unzip -qo {zip_q} -d \"$t\"\n\
         elif command -v python3 >/dev/null 2>&1; then python3 -m zipfile -e {zip_q} \"$t\"\n\
         else rmdir \"$t\"; echo RONNIE_NO_UNZIP >&2; exit 127; fi || {{ rm -rf \"$t\"; exit 1; }}\n\
         one=$(ls -A \"$t\")\n\
         if [ \"$(ls -A \"$t\" | wc -l)\" -eq 1 ] && [ ! -e \"./$one\" ] && [ ! -L \"./$one\" ]; then mv \"$t/$one\" \"./$one\" && rmdir \"$t\"\n\
         elif [ -e {out_q} ]; then echo \"{out} exists\" >&2; rm -rf \"$t\"; exit 1\n\
         else mv \"$t\" {out_q}; fi",
        sh_quote(dir)
    )
}

/// Extracts zip `name` of `dir` as `unzip_script` does, on this computer.
fn unzip_local(dir: &std::path::Path, name: &str, out: &str) -> Result<(), String> {
    let temp = dir.join(format!(".ronnie-unzip-{}", std::process::id()));
    std::fs::create_dir(&temp).map_err(|e| format!("{} : {e}", dir.display()))?;
    let extracted = std::fs::File::open(dir.join(name)).map_err(|e| e.to_string()).and_then(|f| {
        let mut archive = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| e.to_string())?;
        archive.extract(&temp).map_err(|e| e.to_string())
    });
    let kept = extracted.and_then(|_| {
        let items: Vec<_> = std::fs::read_dir(&temp).map_err(|e| e.to_string())?.flatten().collect();
        if let [one] = items.as_slice() {
            let target = dir.join(one.file_name());
            if target.symlink_metadata().is_err() {
                std::fs::rename(one.path(), &target).map_err(|e| e.to_string())?;
                return std::fs::remove_dir(&temp).map_err(|e| e.to_string());
            }
        }
        let target = dir.join(out);
        if target.symlink_metadata().is_ok() {
            return Err(format!("{out} exists"));
        }
        std::fs::rename(&temp, &target).map_err(|e| e.to_string())
    });
    kept.map_err(|e| {
        let _ = std::fs::remove_dir_all(&temp);
        format!("{name} : {e}")
    })
}

/// `time` as a zip entry's date, in local time (what unzip tools show); 1980, zip's earliest, if out of range.
pub(super) fn zip_time(time: std::time::SystemTime) -> zip::DateTime {
    use chrono::{Datelike as _, Timelike as _};
    let t = chrono::DateTime::<chrono::Local>::from(time);
    zip::DateTime::from_date_and_time(
        u16::try_from(t.year()).unwrap_or(0),
        t.month() as u8,
        t.day() as u8,
        t.hour() as u8,
        t.minute() as u8,
        t.second() as u8,
    )
    .unwrap_or_default()
}

/// Zips `names` of `dir` into `out` (in `dir`, which must not exist yet); links are stored as links.
fn zip_local(dir: &std::path::Path, names: &[String], out: &str) -> Result<(), String> {
    use std::io::Write as _;
    use zip::write::SimpleFileOptions;
    let target = dir.join(out);
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&target).map_err(|e| format!("{} : {e}", target.display()))?;
    let written: std::io::Result<()> = (|| {
        let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
        let base = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut stack: Vec<(std::path::PathBuf, String)> = names.iter().map(|n| (dir.join(n), n.clone())).collect();
        while let Some((path, name)) = stack.pop() {
            if path == target {
                continue;
            }
            let meta = path.symlink_metadata()?;
            #[cfg(unix)]
            let mode = { use std::os::unix::fs::PermissionsExt; meta.permissions().mode() };
            #[cfg(not(unix))]
            let mode = if meta.is_dir() { 0o755 } else { 0o644 };
            let options = base
                .unix_permissions(mode & 0o7777)
                .large_file(meta.len() >= u32::MAX as u64)
                .last_modified_time(zip_time(meta.modified().unwrap_or_else(|_| std::time::SystemTime::now())));
            if meta.file_type().is_symlink() {
                zip.add_symlink(&name, std::fs::read_link(&path)?.to_string_lossy(), options)?;
            } else if meta.is_dir() {
                zip.add_directory(format!("{name}/"), options)?;
                for entry in std::fs::read_dir(&path)? {
                    let entry = entry?;
                    stack.push((entry.path(), format!("{name}/{}", entry.file_name().to_string_lossy())));
                }
            } else {
                zip.start_file(&name, options)?;
                std::io::copy(&mut std::fs::File::open(&path)?, &mut zip)?;
            }
        }
        zip.finish()?.flush()
    })();
    written.map_err(|e| {
        let _ = std::fs::remove_file(&target);
        format!("{out} : {e}")
    })
}

/// A free name for a copy of `name`: "a copie.txt", then "a copie 2.txt"... (the extension stays last;
/// folders and dotfiles keep their whole name first).
fn copy_name(name: &str, suffix: &str, taken: &HashSet<String>) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    (1..)
        .map(|n| if n == 1 { format!("{stem} {suffix}{ext}") } else { format!("{stem} {suffix} {n}{ext}") })
        .find(|c| !taken.contains(c))
        .unwrap()
}

/// "a (1).txt", "a (2).txt"...: the first that `taken` says is free (the extension stays last; folders
/// and dotfiles keep their whole name first).
fn numbered_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    (1..).map(|n| format!("{stem} ({n}){ext}")).find(|c| !taken(c)).unwrap()
}

/// Moves a downloaded item into place, never over something there; copied when on another disk.
fn move_aside(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    if to.symlink_metadata().is_ok() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    copy_local(from, to)
}

/// Copies a file or a folder tree (symbolic links are copied as links), never over something existing.
/// Copies `from` to `to`, replacing what is there: a folder onto a folder is merged.
fn copy_local_over(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    let (Ok(source), Ok(target)) = (from.symlink_metadata(), to.symlink_metadata()) else {
        return copy_local(from, to);
    };
    if source.is_dir() && target.is_dir() {
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_local_over(&entry.path(), &to.join(entry.file_name()))?;
        }
        return Ok(());
    }
    if target.is_dir() { std::fs::remove_dir_all(to) } else { std::fs::remove_file(to) }?;
    copy_local(from, to)
}

fn copy_local(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    if to.symlink_metadata().is_ok() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    let meta = from.symlink_metadata()?;
    if meta.file_type().is_symlink() {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(std::fs::read_link(from)?, to);
        #[cfg(not(unix))]
        return std::fs::copy(from, to).map(|_| ());
    }
    if meta.is_dir() {
        std::fs::create_dir(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_local(&entry.path(), &to.join(entry.file_name()))?;
        }
        std::fs::set_permissions(to, meta.permissions())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// A new temporary folder for remote files dragged out; the ones of earlier drags (a day old) go.
fn drag_out_dir() -> std::path::PathBuf {
    let root = std::env::temp_dir().join("ronnie-drag");
    let day = std::time::Duration::from_secs(24 * 3600);
    for entry in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        if entry.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age > day)) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    root.join(format!("{}-{stamp}", std::process::id()))
}

/// Where the pointer is, in this window's points, while files are dragged from another app. macOS
/// doesn't tell the window during such a drag: the system is asked.
pub(super) fn drag_pointer(ctx: &egui::Context) -> Option<Pos2> {
    #[cfg(target_os = "macos")]
    {
        let inner = ctx.input(|i| i.viewport().inner_rect)?;
        let (x, y) = macos_cursor()?;
        // The system counts in its points; egui's are zoomed.
        let zoom = ctx.zoom_factor();
        Some(Pos2::new(x as f32 / zoom, y as f32 / zoom) - inner.min.to_vec2())
    }
    #[cfg(not(target_os = "macos"))]
    ctx.input(|i| i.pointer.latest_pos())
}

/// The mouse on screen, in points from the top left of the main screen (as the windows are placed).
#[cfg(target_os = "macos")]
fn macos_cursor() -> Option<(f64, f64)> {
    use objc2::encode::{Encode, Encoding};
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)]
    struct Point {
        x: f64,
        y: f64,
    }
    // SAFETY: the layout of CGPoint, CGSize and CGRect (two f64s; a point and a size).
    unsafe impl Encode for Point {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)]
    struct Size {
        width: f64,
        height: f64,
    }
    unsafe impl Encode for Size {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)]
    struct Frame {
        origin: Point,
        size: Size,
    }
    unsafe impl Encode for Frame {
        const ENCODING: Encoding = Encoding::Struct("CGRect", &[Point::ENCODING, Size::ENCODING]);
    }
    // SAFETY: AppKit class methods and properties, read on the main thread (the UI's).
    unsafe {
        let mouse: Point = msg_send![AnyClass::get(c"NSEvent")?, mouseLocation];
        // The system counts from the bottom of the main screen (the first one).
        let screens: *mut AnyObject = msg_send![AnyClass::get(c"NSScreen")?, screens];
        let main: *mut AnyObject = msg_send![screens, firstObject];
        let main = main.as_ref()?;
        let frame: Frame = msg_send![main, frame];
        Some((mouse.x, frame.size.height - mouse.y))
    }
}

/// A local file for the editor, with its modification time.
/// Writes what `editor` saves of a file of this computer: refused, unless `force`d, when the file changed
/// since it was read (`mtime`).
pub(super) fn save_local(editor: &mut Editor, data: &[u8], mtime: Option<i64>, force: bool, t: &Strings) {
    let path = std::path::Path::new(&editor.path);
    let (result, conflict) = if !force && local_mtime(path) != mtime {
        (Err(String::new()), true)
    } else {
        // Written in place: the file keeps its permissions.
        (std::fs::write(path, data).map(|_| local_mtime(path)).map_err(|e| format!("{} : {e}", path.display())), false)
    };
    editor.saved(result, conflict, t);
}

pub(super) fn read_local_file(path: &str, t: &Strings) -> Result<(Vec<u8>, Option<i64>), String> {
    let p = std::path::Path::new(path);
    let meta = std::fs::metadata(p).map_err(|e| format!("{path} : {e}"))?;
    if meta.len() > sftp::MAX_EDIT {
        return Err(t.editor_too_big.to_owned());
    }
    let data = std::fs::read(p).map_err(|e| format!("{path} : {e}"))?;
    Ok((data, local_mtime(p)))
}

/// Part of a local file for the viewer: (offset, bytes, file size).
fn read_local_range(path: &str, offset: u64, len: u64, tail: bool) -> Result<(u64, Vec<u8>, u64), String> {
    use std::io::{Read as _, Seek as _};
    let mut file = std::fs::File::open(path).map_err(|e| format!("{path} : {e}"))?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let len = len.min(sftp::MAX_RANGE);
    let offset = if tail { size.saturating_sub(len) } else { offset.min(size) };
    file.seek(std::io::SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
    let mut data = Vec::with_capacity(len as usize);
    file.take(len).read_to_end(&mut data).map_err(|e| format!("{path} : {e}"))?;
    Ok((offset, data, size))
}

fn local_mtime(path: &std::path::Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
}

fn local_entry(entry: &std::fs::DirEntry) -> Option<Entry> {
    let meta = std::fs::symlink_metadata(entry.path()).ok()?;
    let is_link = meta.file_type().is_symlink();
    let target = if is_link { std::fs::metadata(entry.path()).ok() } else { None };
    let is_dir = target.as_ref().map_or(meta.is_dir(), |m| m.is_dir());
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        Some(meta.permissions().mode() & 0o7777)
    };
    #[cfg(not(unix))]
    let mode = None;
    Some(Entry {
        name: entry.file_name().to_string_lossy().into_owned(),
        is_dir,
        is_link,
        size: meta.len(),
        mtime: meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64),
        mode,
        owner: None,
    })
}

/// A small drawn icon (emoji fonts lack or garble 📁 📄): a folder in the theme's accent color, or a
/// page with a folded corner; a link gets a small arrow.
/// What a file is, for its icon.
#[derive(Clone, Copy, PartialEq, Debug)]
enum FileKind {
    Folder,
    Image,
    Video,
    Audio,
    Archive,
    Code,
    Script,
    Config,
    Text,
    Document,
    Database,
    Key,
    Other,
}

impl FileKind {
    /// From the name (extension or well-known names); an executable without extension is a script.
    fn of(name: &str, is_dir: bool, mode: Option<u32>) -> Self {
        if is_dir {
            return Self::Folder;
        }
        let lower = name.to_lowercase();
        match lower.as_str() {
            "dockerfile" | "makefile" | "containerfile" | "gemfile" | "rakefile" | "vagrantfile" => return Self::Code,
            "id_rsa" | "id_ed25519" | "id_ecdsa" | "id_dsa" | "authorized_keys" | "known_hosts" => return Self::Key,
            "license" | "readme" | "changelog" | "authors" | "todo" => return Self::Text,
            _ => {}
        }
        if lower.starts_with(".env") || matches!(lower.as_str(), ".htaccess" | ".gitignore" | ".gitattributes" | ".editorconfig" | ".npmrc" | ".bashrc" | ".zshrc" | ".profile" | ".bash_profile" | "crontab") {
            return Self::Config;
        }
        let ext = lower.rsplit_once('.').map_or("", |(_, e)| e);
        match ext {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "tif" | "tiff" | "heic" | "avif" | "psd" | "xcf" => Self::Image,
            "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" | "wmv" | "flv" | "mpg" | "mpeg" => Self::Video,
            "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" | "wma" | "mid" | "midi" => Self::Audio,
            "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "zst" | "deb" | "rpm" | "dmg" | "iso" | "jar" | "war" | "apk" | "pkg" => Self::Archive,
            "rs" | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "py" | "php" | "rb" | "go" | "c" | "h" | "cpp" | "cc" | "hpp" | "java" | "kt" | "swift"
            | "vue" | "svelte" | "cs" | "lua" | "pl" | "html" | "htm" | "css" | "scss" | "sass" | "less" | "xml" | "twig" | "dart" | "scala" | "ex" | "exs" => Self::Code,
            "sh" | "bash" | "zsh" | "fish" | "ksh" | "bat" | "cmd" | "ps1" | "command" => Self::Script,
            "json" | "jsonc" | "yml" | "yaml" | "toml" | "ini" | "conf" | "cfg" | "cnf" | "env" | "properties" | "lock" | "plist" | "service" | "timer" | "neon" => Self::Config,
            "txt" | "md" | "markdown" | "rst" | "log" | "csv" | "tsv" | "nfo" => Self::Text,
            "pdf" | "doc" | "docx" | "odt" | "rtf" | "xls" | "xlsx" | "ods" | "ppt" | "pptx" | "odp" | "epub" | "pages" | "numbers" => Self::Document,
            "sql" | "sqlite" | "sqlite3" | "db" | "dump" | "mdb" => Self::Database,
            "pem" | "key" | "crt" | "cer" | "der" | "p12" | "pfx" | "pub" | "csr" | "gpg" | "asc" | "ppk" => Self::Key,
            "" if mode.is_some_and(|m| m & 0o111 != 0) => Self::Script,
            _ => Self::Other,
        }
    }

    fn color(self, theme: &Theme) -> Color32 {
        match self {
            Self::Folder => theme.accent.gamma_multiply(0.85),
            Self::Image => theme.ansi[5],
            Self::Video => theme.ansi[1],
            Self::Audio => theme.ansi[6],
            Self::Archive => theme.ansi[3],
            Self::Code => theme.ansi[4],
            Self::Script => theme.ansi[2],
            Self::Config => theme.ansi[11],
            Self::Text | Self::Other => theme.text_muted,
            Self::Document => theme.ansi[9],
            Self::Database => theme.ansi[14],
            Self::Key => theme.ansi[3],
        }
    }
}

/// A folder, or a page with the file kind's color and a small drawing; hidden files are dimmed.
pub(super) fn paint_file_icon(painter: &egui::Painter, rect: Rect, name: &str, is_dir: bool, is_link: bool, mode: Option<u32>, theme: &Theme) {
    let r = rect.shrink(1.0);
    let kind = FileKind::of(name, is_dir, mode);
    let hidden = name.starts_with('.') && name.len() > 1;
    let color = if hidden { kind.color(theme).gamma_multiply(0.55) } else { kind.color(theme) };
    if kind == FileKind::Folder {
        let tab = Rect::from_min_size(r.min + Vec2::new(0.0, 1.0), Vec2::new(r.width() * 0.45, r.height() * 0.3));
        painter.rect_filled(tab, 1.5, color);
        let body = Rect::from_min_max(Pos2::new(r.min.x, r.min.y + r.height() * 0.22), r.max);
        painter.rect_filled(body, 2.0, color);
    } else {
        let page = Rect::from_center_size(r.center(), Vec2::new(r.width() * 0.76, r.height()));
        let fold = page.width() * 0.35;
        let points = vec![page.left_top(), Pos2::new(page.max.x - fold, page.min.y), Pos2::new(page.max.x, page.min.y + fold), page.right_bottom(), page.left_bottom()];
        if kind != FileKind::Other && kind != FileKind::Text {
            painter.add(egui::Shape::convex_polygon(points.clone(), color.gamma_multiply(0.18), Stroke::NONE));
        }
        painter.add(egui::Shape::closed_line(points, Stroke::new(1.2, color)));
        painter.line_segment([Pos2::new(page.max.x - fold, page.min.y), Pos2::new(page.max.x - fold, page.min.y + fold)], Stroke::new(1.0, color));
        painter.line_segment([Pos2::new(page.max.x - fold, page.min.y + fold), Pos2::new(page.max.x, page.min.y + fold)], Stroke::new(1.0, color));
        // The drawing, in the lower part of the page.
        let g = Rect::from_min_max(Pos2::new(page.min.x + 2.0, page.min.y + fold + 1.0), Pos2::new(page.max.x - 2.0, page.max.y - 2.0));
        let (c, w, h) = (g.center(), g.width(), g.height());
        let thin = Stroke::new(1.1, color);
        match kind {
            FileKind::Image => {
                painter.add(egui::Shape::convex_polygon(vec![Pos2::new(g.min.x, g.max.y), Pos2::new(g.min.x + w * 0.4, g.min.y + h * 0.35), Pos2::new(g.min.x + w * 0.7, g.max.y)], color, Stroke::NONE));
                painter.add(egui::Shape::convex_polygon(vec![Pos2::new(g.min.x + w * 0.5, g.max.y), Pos2::new(g.min.x + w * 0.75, g.min.y + h * 0.55), Pos2::new(g.max.x, g.max.y)], color, Stroke::NONE));
                painter.circle_filled(Pos2::new(g.max.x - w * 0.15, g.min.y + h * 0.1), 1.1, color);
            }
            FileKind::Video => {
                painter.add(egui::Shape::convex_polygon(vec![Pos2::new(c.x - w * 0.3, g.min.y), Pos2::new(c.x + w * 0.4, c.y), Pos2::new(c.x - w * 0.3, g.max.y)], color, Stroke::NONE));
            }
            FileKind::Audio => {
                let head = Pos2::new(c.x - w * 0.15, g.max.y - 1.5);
                painter.circle_filled(head, 1.7, color);
                painter.line_segment([head + Vec2::new(1.5, 0.0), Pos2::new(head.x + 1.5, g.min.y)], thin);
                painter.line_segment([Pos2::new(head.x + 1.5, g.min.y), Pos2::new(g.max.x, g.min.y + 1.5)], thin);
            }
            FileKind::Archive => {
                let x = page.max.x - fold - 0.5;
                let mut y = page.min.y + 1.0;
                let mut left = true;
                while y < page.max.y - 3.0 {
                    let (a, b) = if left { (x - 1.8, x) } else { (x, x + 1.8) };
                    painter.line_segment([Pos2::new(a, y), Pos2::new(b, y)], Stroke::new(1.2, color));
                    y += 1.6;
                    left = !left;
                }
                painter.rect_filled(Rect::from_center_size(Pos2::new(x, page.max.y - 2.5), Vec2::new(3.0, 2.5)), 0.5, color);
            }
            FileKind::Code => {
                let (l, rr, m) = (g.min.x, g.max.x, c.y);
                painter.line_segment([Pos2::new(l + w * 0.35, m - h * 0.45), Pos2::new(l, m)], thin);
                painter.line_segment([Pos2::new(l, m), Pos2::new(l + w * 0.35, m + h * 0.45)], thin);
                painter.line_segment([Pos2::new(rr - w * 0.35, m - h * 0.45), Pos2::new(rr, m)], thin);
                painter.line_segment([Pos2::new(rr, m), Pos2::new(rr - w * 0.35, m + h * 0.45)], thin);
            }
            FileKind::Script => {
                painter.line_segment([Pos2::new(g.min.x, g.min.y), Pos2::new(g.min.x + w * 0.35, c.y)], thin);
                painter.line_segment([Pos2::new(g.min.x + w * 0.35, c.y), Pos2::new(g.min.x, g.max.y)], thin);
                painter.line_segment([Pos2::new(c.x, g.max.y), Pos2::new(g.max.x, g.max.y)], thin);
            }
            FileKind::Config => {
                painter.circle_stroke(c, (w.min(h) * 0.38).max(1.5), thin);
                painter.circle_filled(c, 0.9, color);
                for (dx, dy) in [(0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)] {
                    let rad = (w.min(h) * 0.38).max(1.5);
                    painter.line_segment([c + Vec2::new(dx, dy) * rad, c + Vec2::new(dx, dy) * (rad + 1.4)], thin);
                }
            }
            FileKind::Text | FileKind::Document => {
                for (i, part) in [1.0, 0.7, 0.9].into_iter().enumerate() {
                    let y = g.min.y + 0.5 + i as f32 * (h / 2.6);
                    painter.line_segment([Pos2::new(g.min.x, y), Pos2::new(g.min.x + w * part, y)], Stroke::new(1.0, color));
                }
            }
            FileKind::Database => {
                for i in 0..3 {
                    let y = g.min.y + i as f32 * (h / 3.0);
                    painter.rect_filled(Rect::from_min_size(Pos2::new(g.min.x, y), Vec2::new(w, (h / 3.0 - 0.8).max(1.0))), 1.0, color);
                }
            }
            FileKind::Key => {
                let ring = Pos2::new(g.min.x + 1.6, c.y);
                painter.circle_stroke(ring, 1.6, thin);
                painter.line_segment([ring + Vec2::new(1.6, 0.0), Pos2::new(g.max.x, c.y)], thin);
                painter.line_segment([Pos2::new(g.max.x - 0.5, c.y), Pos2::new(g.max.x - 0.5, c.y + 1.8)], thin);
            }
            FileKind::Folder | FileKind::Other => {}
        }
    }
    if is_link {
        let a = Pos2::new(r.min.x + 1.0, r.max.y - 1.0);
        painter.line_segment([a, a + Vec2::new(5.0, -5.0)], Stroke::new(1.4, theme.text));
        painter.line_segment([a + Vec2::new(5.0, -5.0), a + Vec2::new(1.5, -5.0)], Stroke::new(1.4, theme.text));
        painter.line_segment([a + Vec2::new(5.0, -5.0), a + Vec2::new(5.0, -1.5)], Stroke::new(1.4, theme.text));
    }
}

/// "12,3 Mo" / "12.3 MB".
pub(super) fn format_size(bytes: u64, t: &Strings) -> String {
    let units = [t.unit_b, t.unit_kb, t.unit_mb, t.unit_gb, t.unit_tb];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let text = if unit == 0 { format!("{bytes}") } else { format!("{value:.1}") };
    let text = if t.decimal_comma { text.replace('.', ",") } else { text };
    format!("{text} {}", units[unit])
}

fn format_time(mtime: Option<i64>) -> String {
    use chrono::TimeZone as _;
    mtime.and_then(|s| chrono::Local.timestamp_opt(s, 0).single()).map(|d| d.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

/// "drwxr-xr-x" style, with setuid / setgid / sticky shown as s / S / t / T like `ls`.
pub(super) fn mode_string(mode: u32, is_dir: bool) -> String {
    let mut s = String::with_capacity(10);
    s.push(if is_dir { 'd' } else { '-' });
    for (shift, special, mark) in [(6, 0o4000, 's'), (3, 0o2000, 's'), (0, 0o1000, 't')] {
        let bits = (mode >> shift) & 7;
        s.push(if bits & 4 != 0 { 'r' } else { '-' });
        s.push(if bits & 2 != 0 { 'w' } else { '-' });
        let exec = bits & 1 != 0;
        s.push(match (mode & special != 0, exec) {
            (true, true) => mark,
            (true, false) => mark.to_ascii_uppercase(),
            (false, true) => 'x',
            (false, false) => '-',
        });
    }
    s
}

/// A name typed for a new file or folder: a plain name, never a path.
fn valid_new_name(name: &str) -> bool {
    sftp::valid_name(name) && !(cfg!(windows) && name.ends_with(['.', ' ']))
}

/// A name as shown: control characters and text-direction overrides (which could disguise
/// "fichier.txt" as something else) are replaced.
fn display_name(name: &str) -> String {
    name.chars().map(|c| if c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}') { '�' } else { c }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_durations() {
        assert_eq!(duration_text(0.2), "< 1 s");
        assert_eq!(duration_text(45.4), "45 s");
        assert_eq!(duration_text(185.0), "3 min 05 s");
        assert_eq!(duration_text(4320.0), "1 h 12 min");
    }

    /// Needs a screen (not in CI).
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn reads_the_mouse_from_the_system() {
        let (x, y) = macos_cursor().expect("mouse location");
        assert!(x.is_finite() && y.is_finite());
    }

    #[test]
    fn formats_modes_and_sizes() {
        assert_eq!(mode_string(0o755, true), "drwxr-xr-x");
        assert_eq!(mode_string(0o640, false), "-rw-r-----");
        assert_eq!(mode_string(0o4755, false), "-rwsr-xr-x");
        assert_eq!(mode_string(0o1777, true), "drwxrwxrwt");
        assert_eq!(display_name("a\u{202E}txt.exe"), "a�txt.exe");
        let fr = crate::i18n::Lang::Fr.strings();
        assert_eq!(format_size(512, fr), "512 o");
        assert_eq!(format_size(1536, fr), "1,5 Ko");
        assert_eq!(format_size(5 * 1024 * 1024, crate::i18n::Lang::En.strings()), "5.0 MB");
    }

    #[test]
    fn names_copies() {
        let taken: HashSet<String> = ["a copy.txt".to_owned()].into();
        assert_eq!(copy_name("a.txt", "copy", &taken), "a copy 2.txt");
        assert_eq!(copy_name("dir", "copy", &taken), "dir copy");
        assert_eq!(copy_name(".env", "copy", &taken), ".env copy");
        assert_eq!(numbered_name("a.txt", |n| n == "a (1).txt"), "a (2).txt");
        assert_eq!(numbered_name("dir", |_| false), "dir (1)");
        assert_eq!(numbered_name(".env", |_| false), ".env (1)");
    }

    #[test]
    fn knows_file_kinds() {
        assert_eq!(FileKind::of("photo.JPG", false, None), FileKind::Image);
        assert_eq!(FileKind::of("docker-compose.yml", false, None), FileKind::Config);
        assert_eq!(FileKind::of(".env.local", false, None), FileKind::Config);
        assert_eq!(FileKind::of("backup.tar.gz", false, None), FileKind::Archive);
        assert_eq!(FileKind::of("deploy", false, Some(0o755)), FileKind::Script);
        assert_eq!(FileKind::of("id_ed25519", false, None), FileKind::Key);
        assert_eq!(FileKind::of("src", true, None), FileKind::Folder);
    }

    #[cfg(unix)]
    #[test]
    fn zips_here_and_on_a_server() {
        let base = std::env::temp_dir().join(format!("ronnie-zip-{}", std::process::id()));
        std::fs::create_dir_all(base.join("it's dir/sub")).unwrap();
        std::fs::write(base.join("it's dir/sub/a.txt"), b"hello").unwrap();
        std::fs::write(base.join("-b.txt"), b"world").unwrap();
        let names = vec!["it's dir".to_owned(), "-b.txt".to_owned()];

        zip_local(&base, &names, "local.zip").unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(base.join("local.zip")).unwrap()).unwrap();
        let mut listed: Vec<String> = archive.file_names().map(str::to_owned).collect();
        listed.sort();
        assert_eq!(listed, ["-b.txt", "it's dir/", "it's dir/sub/", "it's dir/sub/a.txt"]);
        let mut text = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("it's dir/sub/a.txt").unwrap(), &mut text).unwrap();
        assert_eq!(text, "hello");
        assert!(zip_local(&base, &names, "local.zip").is_err(), "never over an existing file");

        // The server's script, run by sh here (zip or python3 needed).
        let script = zip_script(&base.display().to_string(), &names, "remote.zip");
        let status = std::process::Command::new("sh").arg("-c").arg(&script).status().unwrap();
        if status.code() != Some(127) {
            assert!(status.success());
            let archive = zip::ZipArchive::new(std::fs::File::open(base.join("remote.zip")).unwrap()).unwrap();
            assert!(archive.file_names().any(|n| n.ends_with("sub/a.txt")));
            let again = std::process::Command::new("sh").arg("-c").arg(&script).status().unwrap();
            assert!(!again.success(), "never over an existing archive");
        }
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn extracts_here_and_on_a_server() {
        let base = std::env::temp_dir().join(format!("ronnie-unzip-{}", std::process::id()));
        std::fs::create_dir_all(base.join("it's dir/sub")).unwrap();
        std::fs::write(base.join("it's dir/sub/a.txt"), b"hello").unwrap();
        std::fs::write(base.join("-b.txt"), b"world").unwrap();
        zip_local(&base, &["it's dir".to_owned()], "one.zip").unwrap();
        zip_local(&base, &["it's dir".to_owned(), "-b.txt".to_owned()], "two.zip").unwrap();
        let script = |dir: &std::path::Path, name: &str, out: &str| {
            let status = std::process::Command::new("sh").arg("-c").arg(unzip_script(&dir.display().to_string(), name, out)).status().unwrap();
            if status.success() { Ok(()) } else { Err(status.code()) }
        };
        for (here, remote) in [("local", false), ("remote", true)] {
            let dir = base.join(here);
            std::fs::create_dir(&dir).unwrap();
            for zip in ["one.zip", "two.zip"] {
                std::fs::copy(base.join(zip), dir.join(zip)).unwrap();
            }
            let extract = |name: &str, out: &str| if remote { script(&dir, name, out).map_err(|e| format!("{e:?}")) } else { unzip_local(&dir, name, out) };
            if remote && extract("one.zip", "one") == Err("Some(127)".to_owned()) {
                continue; // Neither unzip nor python3 here.
            }
            if !remote {
                extract("one.zip", "one").unwrap();
            }
            // A single folder comes out as itself, the rest in a folder named after the archive.
            assert_eq!(std::fs::read(dir.join("it's dir/sub/a.txt")).unwrap(), b"hello");
            extract("two.zip", "two").unwrap();
            assert_eq!(std::fs::read(dir.join("two/-b.txt")).unwrap(), b"world");
            // Its name taken, the single folder goes in a folder too.
            extract("one.zip", "one").unwrap();
            assert!(dir.join("one/it's dir/sub/a.txt").is_file());
            assert!(extract("two.zip", "two").is_err(), "never over an existing folder");
            let left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with('.')).collect();
            assert!(left.is_empty(), "no temporary folder left: {left:?}");
        }
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// The scripts copying and deleting on the server, run by sh here (a Unix one: Windows paths are no
    /// server's).
    #[cfg(unix)]
    #[test]
    fn copies_and_deletes_with_server_commands() {
        let base = std::env::temp_dir().join(format!("ronnie-sh-{}", std::process::id()));
        std::fs::create_dir_all(base.join("it's dir/sub")).unwrap();
        std::fs::write(base.join("it's dir/sub/a.txt"), b"hello").unwrap();
        std::os::unix::fs::symlink("sub/a.txt", base.join("it's dir/link")).unwrap();
        let root = base.canonicalize().unwrap().display().to_string();
        let sh = |script: &str| std::process::Command::new("sh").arg("-c").arg(script).output().unwrap();

        let pair = (sftp::join(&root, "it's dir"), sftp::join(&root, "copy"));
        assert!(sh(&copy_script(std::slice::from_ref(&pair), false)).status.success());
        assert_eq!(std::fs::read(base.join("copy/sub/a.txt")).unwrap(), b"hello");
        assert!(base.join("copy/link").symlink_metadata().unwrap().file_type().is_symlink(), "links stay links");
        let again = sh(&copy_script(std::slice::from_ref(&pair), false));
        assert!(!again.status.success() && String::from_utf8_lossy(&again.stderr).contains("already exists"));
        // Replaced: a folder merged (what only the copy has stays), a file overwritten, a file onto a folder.
        std::fs::write(base.join("copy/sub/a.txt"), b"old").unwrap();
        std::fs::write(base.join("copy/only-here.txt"), b"kept").unwrap();
        std::fs::write(base.join("file.txt"), b"new").unwrap();
        std::fs::create_dir_all(base.join("was-a-dir/x")).unwrap();
        let replaced = sh(&copy_script(&[pair.clone(), (sftp::join(&root, "file.txt"), sftp::join(&root, "was-a-dir"))], true));
        assert!(replaced.status.success(), "{}", String::from_utf8_lossy(&replaced.stderr));
        assert_eq!(std::fs::read(base.join("copy/sub/a.txt")).unwrap(), b"hello");
        assert_eq!(std::fs::read(base.join("copy/only-here.txt")).unwrap(), b"kept");
        assert_eq!(std::fs::read(base.join("was-a-dir")).unwrap(), b"new");
        std::fs::remove_file(base.join("file.txt")).unwrap();
        std::fs::remove_file(base.join("was-a-dir")).unwrap();

        assert!(remove_script(&["/".into()]).is_none());
        assert!(remove_script(&[sftp::join(&root, "..")]).is_none());
        let script = remove_script(&[sftp::join(&root, "copy"), sftp::join(&root, "it's dir")]).unwrap();
        assert!(sh(&script).status.success());
        assert!(std::fs::read_dir(&base).unwrap().next().is_none());
        std::fs::remove_dir_all(&base).unwrap();
    }
}

/// A horizontal line that can be dragged up and down: how far it moved this frame.
fn row_splitter(ui: &mut Ui, id: egui::Id, y: f32, x: egui::Rangef, theme: &Theme) -> Option<f32> {
    let rect = Rect::from_x_y_ranges(x, y - 3.0..=y + 3.0);
    let resp = ui.interact(rect, id, Sense::drag());
    if resp.hovered() || resp.dragged() {
        ui.painter().hline(x, y, Stroke::new(2.0, theme.accent.gamma_multiply(0.8)));
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    (resp.dragged() && resp.drag_delta().y != 0.0).then(|| resp.drag_delta().y)
}

/// A duration as read: "45 s", "3 min 05 s", "1 h 12 min" (under a second: "< 1 s").
fn duration_text(secs: f64) -> String {
    let s = secs.round() as u64;
    match s {
        0 => "< 1 s".into(),
        1..=59 => format!("{s} s"),
        60..=3599 => format!("{} min {:02} s", s / 60, s % 60),
        _ => format!("{} h {:02} min", s / 3600, s % 3600 / 60),
    }
}
