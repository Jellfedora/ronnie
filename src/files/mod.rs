//! The file manager of an SSH tab, FileZilla style, without its drawing: this computer on one side, the
//! server on the other, transfers queued with their progress, rename / delete / new folder / move / copy
//! / archives / permissions on either side, and the questions they ask (a name already taken...).
//! The window draws it (ui/shell/sftpview.rs) and opens the files it asks for (`Open`).

pub(crate) mod perms;
pub(crate) mod search;
pub(crate) mod viewer;

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use uuid::Uuid;

use crate::i18n::Strings;
use crate::sftp::{self, Entry, Event, Request};
use crate::ssh::SshHost;
use crate::waker::Waker;
use perms::PermEdit;
use search::{Hit, Search};

/// How making an archive ended.
pub(crate) type ZipResult = Result<(), String>;

/// Where a panel's files are.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Side {
    Local,
    Remote,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum SortBy {
    Name,
    Size,
    Modified,
    Mode,
}


/// Rows dragged out of the window.
struct DragOut {
    from: Side,
    names: Vec<String>,
}

pub(crate) struct Panel {
    /// Current directory (a local path, or an absolute remote path).
    pub(crate) path: String,
    /// The path field, as typed.
    pub(crate) path_text: String,
    pub(crate) entries: Vec<Entry>,
    pub(crate) selected: HashSet<String>,
    /// Last clicked row, for Shift+click ranges.
    pub(crate) anchor: Option<String>,
    /// The row the arrows moved to last: the other end of a Shift range from `anchor`.
    pub(crate) lead: Option<String>,
    pub(crate) sort: (SortBy, bool),
    pub(crate) loading: bool,
    /// Indexes of `entries` in display order, and what it was computed for: rebuilt only when the
    /// entries, the sort or the hidden files setting change (big folders would re-sort every frame).
    pub(crate) order: Vec<usize>,
    pub(crate) order_for: Option<(u64, SortBy, bool, bool)>,
    /// Bumped whenever `entries` is replaced.
    pub(crate) generation: u64,
    /// Items just moved or sent into a folder (its path, their names): selected there once listed, to
    /// be seen at a glance.
    pub(crate) arrived: Option<(String, HashSet<String>)>,
    /// The search under this folder, shown in place of the listing while open.
    pub(crate) search: Option<Box<Search>>,
}

impl Panel {
    pub(crate) fn new(path: String) -> Self {
        Self { path_text: path.clone(), path, entries: Vec::new(), selected: HashSet::new(), anchor: None, lead: None, sort: (SortBy::Name, true), loading: false, order: Vec::new(), order_for: None, generation: 0, arrived: None, search: None }
    }

    pub(crate) fn set_entries(&mut self, entries: Vec<Entry>) {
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
    pub(crate) fn arriving(&mut self, dir: &str, names: impl IntoIterator<Item = String>) {
        self.arrived = Some((dir.to_owned(), names.into_iter().collect()));
    }

    /// Display order: directories first, then the chosen column; hidden files filtered.
    pub(crate) fn ensure_order(&mut self, show_hidden: bool) {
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
    pub(crate) fn ordered_names(&self) -> Vec<String> {
        self.order.iter().map(|&i| self.entries[i].name.clone()).collect()
    }

    /// The arrows: the row `by` rows below (above when negative, clamped to the first and the last),
    /// from the one moved to last, else the one clicked last; the first or the last row when none is
    /// selected. With `extend` (Shift), the selection runs from the anchor to it. Its index, to show it.
    pub(crate) fn step(&mut self, by: isize, extend: bool, show_hidden: bool) -> Option<usize> {
        self.ensure_order(show_hidden);
        let names = self.ordered_names();
        let last = names.len().checked_sub(1)?;
        let at = |n: &Option<String>| n.as_ref().filter(|n| self.selected.contains(*n)).and_then(|n| names.iter().position(|x| x == n));
        let to = match at(&self.lead).or_else(|| at(&self.anchor)) {
            Some(i) => (i as isize).saturating_add(by).clamp(0, last as isize) as usize,
            None if by < 0 => last,
            None => 0,
        };
        let name = names[to].clone();
        match at(&self.anchor).filter(|_| extend) {
            Some(a) => self.selected = names[a.min(to)..=a.max(to)].iter().cloned().collect(),
            None => {
                self.selected = HashSet::from([name.clone()]);
                self.anchor = Some(name.clone());
            }
        }
        self.lead = Some(name);
        Some(to)
    }

    pub(crate) fn selection(&self) -> Vec<String> {
        let mut names: Vec<String> = self.selected.iter().cloned().collect();
        names.sort();
        names
    }
}

#[derive(Clone, PartialEq)]
pub(crate) enum TransferState {
    Queued,
    Running,
    /// Done; how many files were skipped because they already existed.
    Done(u64),
    Failed(String),
}

/// What a line of the queue does.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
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

    /// Counted in items rather than bytes.
    pub(crate) fn items(self) -> bool {
        matches!(self, Kind::Delete | Kind::Move | Kind::Chmod)
    }
}

/// How long a change goes on before it gets a line in the queue (the quick ones stay out of it).
pub(crate) const SHOW_AFTER: std::time::Duration = std::time::Duration::from_millis(400);

/// Printed by the scripts run on the server before anything else (see `run_on_server`).
pub(crate) const SHELL_MARK: &str = "RONNIE_SH";
/// The result of a script the server didn't run: it has no shell for this account.
pub(crate) const NO_SHELL: &str = "\u{0}no shell";

pub(crate) struct Transfer {
    pub(crate) id: u64,
    pub(crate) kind: Kind,
    pub(crate) label: String,
    pub(crate) done: u64,
    pub(crate) total: u64,
    pub(crate) current: String,
    pub(crate) state: TransferState,
    pub(crate) started: Instant,
    /// The recent speed (bytes per second, smoothed), and where it was last measured.
    pub(crate) rate: f64,
    pub(crate) sample: Option<(Instant, u64)>,
    /// How long it took, once done.
    pub(crate) took: Option<std::time::Duration>,
}

impl Transfer {
    pub(crate) fn new(id: u64, kind: Kind, label: String, state: TransferState) -> Self {
        Transfer { id, kind, label, done: 0, total: 0, current: String::new(), state, started: Instant::now(), rate: 0.0, sample: None, took: None }
    }
}

/// A dialog of the file manager.
pub(crate) enum Dialog {
    Rename { side: Side, from: String, text: String },
    Mkdir { side: Side, text: String },
    NewFile { side: Side, text: String },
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
pub(crate) struct PromiseAsk {
    pub(crate) path: String,
    pub(crate) dir: std::path::PathBuf,
    pub(crate) done: std::sync::mpsc::Sender<Result<(), String>>,
}

impl PromiseAsk {
    pub(crate) fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// The answer to "already exists" kept for the rest of the session, when asked to: 0 none, 1 replace,
/// 2 skip, 3 keep both (copies only: the others still ask). Shared by every file manager.
static CONFLICT_CHOICE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Replace (true) or skip (false), if chosen for the session.
pub(crate) fn session_choice() -> Option<bool> {
    match CONFLICT_CHOICE.load(std::sync::atomic::Ordering::Relaxed) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// "Keep both" chosen for the session (copies renamed).
pub(crate) fn session_keep_both() -> bool {
    CONFLICT_CHOICE.load(std::sync::atomic::Ordering::Relaxed) == 3
}

/// Items taken with ⌘ C (or cut with ⌘ X) in a file manager, to paste with ⌘ V.
#[derive(Clone)]
pub(crate) struct Clip {
    pub(crate) side: Side,
    pub(crate) paths: Vec<String>,
    pub(crate) cut: bool,
}

/// The size of the files under `root` on this computer (links not followed).
pub(crate) fn local_dir_size(root: &std::path::Path) -> std::io::Result<u64> {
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
pub(crate) fn move_local(from: &std::path::Path, to: &std::path::Path, overwrite: bool) -> std::io::Result<u64> {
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

pub(crate) enum Status {
    Connecting,
    Ready,
    Closed(String),
}

/// Which program to open a file with.
#[derive(Clone)]
pub(crate) enum OpenWith {
    Default,
    App(crate::openwith::App),
    /// Asked to the user.
    Choose,
}

impl OpenWith {
    pub(crate) fn launch(&self, path: &std::path::Path) {
        match self {
            OpenWith::Default => crate::openwith::open(path),
            OpenWith::App(app) => crate::openwith::open_with(path, app),
            OpenWith::Choose => crate::openwith::choose(path),
        }
    }
}

/// What the sidebar's file tree has done by a file manager of this computer, as from its local panel
/// (the same dialogs, questions about names taken, archives). The items of one are in the same folder.
#[derive(Clone)]
pub(crate) enum TreeOp {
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
    #[allow(dead_code)] // Not in the GPUI file tree's menu yet.
    Delete(Vec<std::path::PathBuf>),
}


/// A file the file manager asks the window to open.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Open {
    /// In the editor (a remote one is being read: its FileRead comes in `file_events`); `line`: shown
    /// once loaded, with the text searched.
    Edit { remote: bool, path: String, name: String, line: Option<(usize, Option<String>)> },
    /// Too big to edit, or watched: read-only, by parts; `follow`: what is added shown as it comes.
    View { remote: bool, path: String, name: String, size: u64, follow: bool },
    /// The images of folder `dir` (`names`, in the panel's order), from the one at `index`.
    Images { remote: bool, dir: String, names: Vec<String>, index: usize },
}

/// A folder typed on `side`, a leading `~` replaced by the home folder (this computer's, or the server
/// account's `home` when known).
pub(crate) fn expand_home(side: Side, typed: &str, home: Option<&str>) -> String {
    match (side, typed.strip_prefix('~')) {
        (Side::Local, Some(rest)) if rest.is_empty() || rest.starts_with(['/', '\\']) => directories::BaseDirs::new().map(|d| format!("{}{rest}", d.home_dir().display())).unwrap_or_else(|| typed.to_owned()),
        (Side::Remote, Some("")) => home.map(str::to_owned).unwrap_or_else(|| typed.to_owned()),
        (Side::Remote, Some(rest)) if rest.starts_with('/') => home.map(|h| sftp::join(h, rest.trim_start_matches('/'))).unwrap_or_else(|| typed.to_owned()),
        _ => typed.to_owned(),
    }
}

/// What the dialogs did to items, told to the window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Change {
    Renamed { side: Side, from: String, to: String },
    Deleted { side: Side, names: Vec<String> },
}

/// An image, by its name (what the preview shows).
pub(crate) fn viewable(name: &str) -> bool {
    let ext = name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_lowercase());
    ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "jfif"].contains(&ext.as_str())
}

pub(crate) struct FileManager {
    /// The SSH host; None: a local terminal's file manager (this computer only, one panel).
    pub(crate) host: Option<Uuid>,
    /// "name · user@address", shown while connecting.
    pub(crate) host_label: Option<String>,
    pub(crate) conn: Option<sftp::Connection>,
    pub(crate) status: Status,
    pub(crate) local: Panel,
    pub(crate) remote: Panel,
    pub(crate) transfers: Vec<Transfer>,
    pub(crate) next_id: u64,
    pub(crate) dialog: Option<Dialog>,
    /// "Always, for this session" ticked in the conflict dialog.
    pub(crate) remember_choice: bool,
    /// What ⌘ C / ⌘ X took, for ⌘ V.
    pub(crate) clip: Option<Clip>,
    /// Sizes of folders asked for (by side and path): None while counting, then the total.
    pub(crate) dir_sizes: HashMap<(Side, String), Option<Result<u64, String>>>,
    /// Folders of this computer being counted.
    pub(crate) local_sizing: Vec<(String, std::sync::mpsc::Receiver<Result<u64, String>>)>,
    /// Folders of the server being counted with its `find`: an Err goes on through SFTP (much slower).
    pub(crate) remote_sizing: Vec<(String, std::sync::mpsc::Receiver<Result<u64, String>>)>,
    pub(crate) error: Option<String>,
    pub(crate) show_hidden: bool,
    /// The panel the keyboard acts on (last clicked).
    pub(crate) active: Side,
    /// The remote home directory, known once connected.
    pub(crate) home: Option<String>,
    /// The terminal's directory when last followed: the file manager goes there again only once the
    /// terminal has moved, not to undo the user's browsing.
    pub(crate) terminal_dir: Option<String>,
    /// A terminal directory under `~`, waiting for the home directory to be known.
    pub(crate) pending_dir: Option<String>,
    /// Files to open (editor, viewer, images), taken by the window.
    pub(crate) opens: Vec<Open>,
    /// What the server sent about the files read or written for the window (FileRead, FileWritten,
    /// Range, FileProgress), taken by it.
    pub(crate) file_events: Vec<Event>,
    /// Items renamed or deleted through the dialogs, for what the window shows of them (the images).
    pub(crate) changes: Vec<Change>,
    /// A file or images shown in place of the panels: they don't follow the terminal meanwhile.
    pub(crate) covered: bool,
    /// The host, for commands run on the server (compressing), and what wakes the window up.
    pub(crate) ssh_host: Option<SshHost>,
    pub(crate) waker: Waker,
    pub(crate) askpass: Option<crate::askpass::Server>,
    /// Folder names for path completion, by side and folder (remote ones asked for in the background).
    pub(crate) dir_cache: HashMap<(bool, String), (Instant, Vec<(String, bool)>)>,
    pub(crate) completion_pending: HashSet<String>,
    /// Work on another thread (archives, local copies and deletions): its line in the queue, and the
    /// result to come.
    pub(crate) jobs: Vec<(u64, Side, std::sync::mpsc::Receiver<ZipResult>)>,
    /// Changes going on whose line isn't shown yet (see SHOW_AFTER).
    pub(crate) pending: Vec<Transfer>,
    /// What to ask the SFTP session for instead, if the server runs no commands (by job).
    pub(crate) fallbacks: HashMap<u64, Request>,
    /// The local panel's share of the width, moved by dragging the line between the panels.
    pub(crate) split: f32,
    /// The queue's height once dragged.
    pub(crate) queue_h: Option<f32>,
    /// Remote items dragged out as promises (macOS): their paths, and where the system wants them.
    pub(crate) promised: Vec<(Vec<String>, std::sync::mpsc::Receiver<crate::dragout::Ask>)>,
    /// Downloads of promised items, by transfer: told when over.
    pub(crate) promise_done: HashMap<u64, std::sync::mpsc::Sender<Result<(), String>>>,
    /// Promised items waiting their turn (one asked about at a time, when its name is taken).
    pub(crate) promise_queue: std::collections::VecDeque<PromiseAsk>,
    /// Promised items downloaded aside to be kept beside the existing one: where they go once there.
    pub(crate) promise_moves: HashMap<u64, (std::path::PathBuf, std::path::PathBuf)>,
    /// Remote items being downloaded to a temporary folder, dragged out from there once they are (the
    /// transfer, and the files to drag).
    pub(crate) preparing: Option<(u64, Vec<std::path::PathBuf>)>,
    /// Remote files being downloaded to a temporary folder, to open with a program once there.
    pub(crate) opening: Vec<(u64, std::path::PathBuf, OpenWith)>,
    /// Counts the local folder's readings: what shows these files elsewhere (the sidebar's tree) reads
    /// them again when it changes.
    pub(crate) readings: u64,
}

impl FileManager {
    /// Starts in the host's last folders (or the home directories).
    pub(crate) fn new(host: &SshHost) -> Self {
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
            clip: None,
            dir_sizes: HashMap::new(),
            local_sizing: Vec::new(),
            remote_sizing: Vec::new(),
            error: None,
            show_hidden: false,
            active: Side::Remote,
            home: None,
            terminal_dir: None,
            pending_dir: None,
            opens: Vec::new(),
            file_events: Vec::new(),
            covered: false,
            changes: Vec::new(),
            ssh_host: None,
            waker: Waker::default(),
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
    pub(crate) fn local(dir: &str) -> Self {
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
    pub(crate) fn for_tree(dir: &str, waker: &Waker) -> Self {
        let mut fm = Self::local(dir);
        fm.waker = waker.clone();
        fm
    }

    /// A local terminal moved to another folder: go there too (only when it moved, not to undo browsing).
    #[allow(dead_code)] // Not taken up by the GPUI interface yet.
    pub(crate) fn follow_local(&mut self, dir: Option<String>) {
        let Some(dir) = dir.filter(|d| self.terminal_dir.as_ref() != Some(d) && std::path::Path::new(d).is_dir()) else { return };
        self.terminal_dir = Some(dir.clone());
        if !self.covered {
            self.open_dir(Side::Local, dir);
        }
    }

    /// Opens the SFTP session; ssh's questions (password, host key) go to the askpass prompter.
    pub(crate) fn connect(&mut self, waker: &Waker, host: &SshHost, askpass: &crate::askpass::Server) {
        self.ssh_host = Some(host.clone());
        self.waker = waker.clone();
        self.askpass = Some(askpass.clone());
        let launch = host.sftp_command();
        match sftp::Connection::open(waker, &launch.program, &launch.args, &launch.env) {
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
    pub(crate) fn follow_terminal(&mut self, dir: Option<String>) {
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
    pub(crate) fn resolve_home(&self, dir: &str) -> Option<String> {
        match dir.strip_prefix('~') {
            Some("") => self.home.clone(),
            Some(rest) if rest.starts_with('/') => self.home.as_deref().map(|h| sftp::join(h, rest.trim_start_matches('/'))),
            _ => Some(dir.to_owned()),
        }
    }

    /// Does what the sidebar's tree asks (see `TreeOp`).
    pub(crate) fn tree_op(&mut self, op: TreeOp, t: &Strings) {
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
                self.count_sizes(Side::Local, &names);
            }
            TreeOp::Delete(paths) => {
                let names = names_in(self, &paths);
                self.dialog = Some(Dialog::Delete { side: Side::Local, names });
            }
        }
    }

    /// The size counted of a local folder: None while counting.
    pub(crate) fn local_size(&self, path: &std::path::Path) -> Option<&Option<Result<u64, String>>> {
        self.dir_sizes.get(&(Side::Local, path.display().to_string()))
    }

    /// Archives being made, or copies.
    pub(crate) fn working(&self) -> bool {
        !self.jobs.is_empty()
    }

    pub(crate) fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }

    /// Opens `name` of `side` in the editor (an image in the preview).
    pub(crate) fn edit(&mut self, side: Side, name: &str) {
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
        self.open_editor(side, path, name.to_owned(), None);
    }

    /// Asks the window to open `path` in the editor (a remote file read from the server meanwhile).
    pub(crate) fn open_editor(&mut self, side: Side, path: String, name: String, line: Option<(usize, Option<String>)>) {
        if side == Side::Remote {
            self.send(Request::ReadFile(path.clone()));
        }
        self.opens.push(Open::Edit { remote: side == Side::Remote, path, name, line });
    }

    /// Reads a remote file again (the editor's « reload », an image of the preview): its FileRead comes
    /// in `file_events`. False when not connected.
    pub(crate) fn read_remote(&self, path: &str) -> bool {
        let ready = self.conn.is_some() && matches!(self.status, Status::Ready);
        if ready {
            self.send(Request::ReadFile(path.to_owned()));
        }
        ready
    }

    /// Writes a remote file the editor saves (refused, unless `force`d, when it changed since `mtime`):
    /// its FileWritten comes in `file_events`. False when not connected.
    pub(crate) fn write_remote(&self, path: &str, data: Vec<u8>, mtime: Option<i64>, force: bool) -> bool {
        let ready = self.conn.is_some() && matches!(self.status, Status::Ready);
        if ready {
            self.send(Request::WriteFile { path: path.to_owned(), data, mtime, force });
        }
        ready
    }

    /// Asks for part of a remote file (the viewer's): its Range comes in `file_events`.
    pub(crate) fn read_range(&self, path: &str, offset: u64, len: u64, tail: bool) -> bool {
        self.conn.as_ref().map(|c| c.send(Request::ReadRange { path: path.to_owned(), offset, len, tail })).is_some()
    }

    /// The editor or the images closed: the panels show again, sizes and dates read anew.
    pub(crate) fn uncovered(&mut self) {
        self.covered = false;
        self.read_local();
        self.list_remote();
    }

    /// Folders completing what is typed in `side`'s path field: (the typed text up to its last
    /// separator, matching names). Nothing while the field shows the current folder.
    pub(crate) fn path_suggestions(&mut self, side: Side) -> (String, Vec<String>) {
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
    pub(crate) fn subfolders(&mut self, side: Side, dir: &str) -> Option<Vec<String>> {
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
    pub(crate) fn remote_entries(&mut self, dir: &str) -> Option<Vec<(String, bool)>> {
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
    pub(crate) fn connecting(&self) -> bool {
        matches!(self.status, Status::Connecting)
    }

    /// The server's home directory, once connected.
    pub(crate) fn remote_home(&self) -> Option<&str> {
        self.home.as_deref()
    }

    /// Opens `name` of `side` in the read-only viewer (any size).
    pub(crate) fn view(&mut self, side: Side, name: &str) {
        self.view_with(side, name, false);
    }

    /// Opens `name` of `side` watched: its end, and what is added to it as it comes (like `tail -f`).
    pub(crate) fn watch(&mut self, side: Side, name: &str) {
        self.view_with(side, name, true);
    }

    fn view_with(&mut self, side: Side, name: &str, follow: bool) {
        let path = self.path_of(side, name);
        let size = match side {
            Side::Local => std::fs::metadata(&path).map_or(0, |m| m.len()),
            Side::Remote => self.panel(side).entries.iter().find(|e| e.name == name).map_or(0, |e| e.size),
        };
        self.opens.push(Open::View { remote: side == Side::Remote, path, name: name.to_owned(), size, follow });
    }

    /// Previews the image `name` of `side`, among the folder's other images (in the panel's order).
    pub(crate) fn preview(&mut self, side: Side, name: &str) {
        let show_hidden = self.show_hidden;
        let panel = self.panel(side);
        panel.ensure_order(show_hidden);
        let mut names: Vec<String> = panel.ordered_names().into_iter().filter(|n| viewable(n) && panel.entries.iter().any(|e| &e.name == n && !e.is_dir)).collect();
        if !names.iter().any(|n| n == name) {
            names = vec![name.to_owned()];
        }
        let index = names.iter().position(|n| n == name).unwrap_or(0);
        let dir = panel.path.clone();
        self.opens.push(Open::Images { remote: side == Side::Remote, dir, names, index });
    }

    /// The side's home folder (this computer's, or the account's on the server).
    pub(crate) fn go_home(&mut self, side: Side) {
        let home = match side {
            Side::Local => directories::BaseDirs::new().map(|d| d.home_dir().display().to_string()),
            Side::Remote => None,
        };
        if let Some(home) = home.or_else(|| self.home.clone()) {
            self.open_dir(side, home);
        }
    }

    /// Lists the side's folder again.
    pub(crate) fn refresh(&mut self, side: Side) {
        match side {
            Side::Local => self.read_local(),
            Side::Remote => self.list_remote(),
        }
    }

    /// Stops line `id` of the queue: a queued one at once, a running one within a moment.
    pub(crate) fn cancel(&mut self, id: u64) {
        if let Some(conn) = &self.conn {
            conn.cancel(id);
        }
        if let Some(tr) = self.transfers.iter_mut().find(|t| t.id == id && t.state == TransferState::Queued) {
            tr.state = TransferState::Failed("cancelled".into());
        }
    }

    /// Transfers not finished yet (to warn before closing).
    pub(crate) fn busy(&self) -> bool {
        !self.jobs.is_empty() || !self.pending.is_empty() || self.transfers.iter().any(|t| matches!(t.state, TransferState::Queued | TransferState::Running))
    }

    /// The folders to remember for the host: (local, remote).
    pub(crate) fn folders(&self) -> (String, Option<String>) {
        (self.local.path.clone(), (!self.remote.path.is_empty()).then(|| self.remote.path.clone()))
    }

    pub(crate) fn send(&self, request: Request) {
        if let Some(conn) = &self.conn {
            conn.send(request);
        }
    }

    pub(crate) fn list_remote(&mut self) {
        if !self.remote.path.is_empty() {
            self.remote.loading = true;
            self.send(Request::List(self.remote.path.clone()));
        }
    }

    pub(crate) fn read_local(&mut self) {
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
    pub(crate) fn poll(&mut self, t: &Strings) {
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
                // The window's (editor, viewer, images).
                e @ (Event::Range { .. } | Event::FileProgress { .. } | Event::FileRead { .. } | Event::FileWritten { .. }) => self.file_events.push(e),
                Event::Found { id, hits, done } => {
                    if let Some(search) = self.remote.search.as_mut().filter(|s| s.sftp == Some(id)) {
                        search.found(hits, done);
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

    pub(crate) fn panel(&mut self, side: Side) -> &mut Panel {
        match side {
            Side::Local => &mut self.local,
            Side::Remote => &mut self.remote,
        }
    }

    pub(crate) fn path_of(&self, side: Side, name: &str) -> String {
        match side {
            Side::Local => std::path::Path::new(&self.local.path).join(name).display().to_string(),
            Side::Remote => sftp::join(&self.remote.path, name),
        }
    }

    pub(crate) fn open_dir(&mut self, side: Side, path: String) {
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

    pub(crate) fn parent_of(side: Side, path: &str) -> String {
        match side {
            Side::Local => std::path::Path::new(path).parent().map(|p| p.display().to_string()).unwrap_or_else(|| path.to_owned()),
            Side::Remote => sftp::parent(path),
        }
    }

    /// Transfers `names` of `from` into the other side's `target` directory, asking first when some
    /// already exist there.
    pub(crate) fn transfer(&mut self, from: Side, names: Vec<String>, target: Option<String>) {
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
    pub(crate) fn start_transfer(&mut self, from: Side, names: Vec<String>, target: String, overwrite: bool) {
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
    /// The window calls it once the rows `names` of side `from` leave it while dragged.
    pub(crate) fn drag_out(&mut self, from: Side, names: Vec<String>) {
        if names.is_empty() || !crate::dragout::button_down() {
            return;
        }
        let payload = (from, names);
        let payload = DragOut { from: payload.0, names: payload.1 };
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
                let waker = self.waker.clone();
                if let Some(asks) = crate::dragout::start_promises(items, std::sync::Arc::new(move || waker.request_repaint())) {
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
    pub(crate) fn open_with(&mut self, side: Side, name: &str, how: OpenWith) {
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
    pub(crate) fn poll_opening(&mut self) {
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
    pub(crate) fn poll_drag_out(&mut self) {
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
                } else {
                    self.waker.request_repaint_after(std::time::Duration::from_millis(50));
                }
            }
            _ => self.preparing = None,
        }
    }

    /// Downloads a promised item where it was dropped: over the item there, or beside it.
    pub(crate) fn download_promise(&mut self, ask: PromiseAsk, choice: PromiseChoice) {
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

    pub(crate) fn mkdir(&mut self, side: Side, name: &str) {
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
    pub(crate) fn new_file(&mut self, side: Side, name: &str) {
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
        self.edit(side, name);
    }

    /// Makes a zip of `names` next to them: "name.zip" for one item, "Archive.zip" for several. On the
    /// server, with its `zip` (or Python's zipfile): nothing goes through this computer.
    pub(crate) fn compress(&mut self, side: Side, names: Vec<String>, t: &Strings) {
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
                let waker = self.waker.clone();
                let (dir, names, out) = (std::path::PathBuf::from(dir), names, out.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(zip_local(&dir, &names, &out));
                    waker.request_repaint();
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
    pub(crate) fn extract(&mut self, side: Side, names: Vec<String>, t: &Strings) {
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
                    let waker = self.waker.clone();
                    let (dir, name, out) = (std::path::PathBuf::from(&dir), name.clone(), out.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(unzip_local(&dir, &name, &out));
                        waker.request_repaint();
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
    pub(crate) fn run_on_server(&mut self, id: u64, script: String, fallback: Option<Request>, t: &Strings) {
        let Some(host) = self.ssh_host.clone() else { return };
        let askpass = self.askpass.clone();
        let no_zip = t.files_no_zip;
        let no_unzip = t.files_no_unzip;
        let read_only = t.files_read_only_dir;
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.waker.clone();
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
            waker.request_repaint();
        });
        self.jobs.push((id, Side::Remote, rx));
        if let Some(fallback) = fallback {
            self.fallbacks.insert(id, fallback);
        }
    }

    pub(crate) fn poll_jobs(&mut self, t: &Strings) {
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
    pub(crate) fn start_op(&mut self, kind: Kind, paths: &[String]) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let label = paths.iter().map(|p| p.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(p)).collect::<Vec<_>>().join(", ");
        self.pending.push(Transfer::new(id, kind, label, TransferState::Running));
        id
    }

    /// Runs `work` on another thread (a big folder doesn't freeze the window), as a change of the queue.
    pub(crate) fn local_op(&mut self, kind: Kind, paths: &[String], work: impl FnOnce() -> ZipResult + Send + 'static) {
        let id = self.start_op(kind, paths);
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            waker.request_repaint();
        });
        self.jobs.push((id, Side::Local, rx));
    }

    /// A line's work is over.
    pub(crate) fn finish(&mut self, id: u64, result: Result<u64, String>) {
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
    pub(crate) fn show_pending(&mut self) {
        let now = Instant::now();
        while let Some(i) = self.pending.iter().position(|t| now.duration_since(t.started) >= SHOW_AFTER) {
            let t = self.pending.remove(i);
            self.transfers.push(t);
        }
        if !self.pending.is_empty() {
            self.waker.request_repaint_after(SHOW_AFTER);
        }
    }

    /// Copies each item next to itself: "a copie.txt", "a copie 2.txt"...
    pub(crate) fn duplicate(&mut self, side: Side, names: &[String], t: &Strings) {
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
    pub(crate) fn copy_into(&mut self, side: Side, from: Vec<String>, dir: &str, t: &Strings) {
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
        // Pasted where they already are: copies beside them, renamed ("a copie.txt"), as Duplicate does.
        let (same, other): (Vec<_>, Vec<_>) = pairs.into_iter().partition(|(from, to)| from == to);
        let pairs = if same.is_empty() { other } else { self.keep_both(side, dir, same, t).into_iter().chain(other).collect() };
        let existing: Vec<String> = existing.into_iter().filter(|n| pairs.iter().any(|(_, to)| &Self::name_of(side, to) == n)).collect();
        if !existing.is_empty() && session_keep_both() {
            return self.copy_kept(side, pairs, &existing, t);
        }
        match (existing.is_empty(), session_choice()) {
            (true, _) => self.copy_paths(side, pairs, false, t),
            (false, Some(replace)) => self.copy_now(side, pairs, &existing, replace, t),
            (false, None) => self.dialog = Some(Dialog::CopyConflict { side, pairs, existing }),
        }
    }

    /// Copies, the items whose names are `existing` where they go renamed ("a copie.txt"): both kept.
    pub(crate) fn copy_kept(&mut self, side: Side, pairs: Vec<(String, String)>, existing: &[String], t: &Strings) {
        let (clash, free): (Vec<_>, Vec<_>) = pairs.into_iter().partition(|(_, to)| existing.contains(&Self::name_of(side, to)));
        let dir = clash.first().map(|(_, to)| parent_of(side, to)).unwrap_or_default();
        let renamed = self.keep_both(side, &dir, clash, t);
        self.copy_paths(side, free.into_iter().chain(renamed).collect(), false, t);
    }

    /// The pairs (from, to) going into folder `dir`, each `to` given a name free there: "a copie.txt",
    /// "a copie 2.txt"...
    fn keep_both(&mut self, side: Side, dir: &str, pairs: Vec<(String, String)>, t: &Strings) -> Vec<(String, String)> {
        let mut taken: HashSet<String> = match side {
            Side::Local => std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default(),
            Side::Remote => self.remote_entries(dir).unwrap_or_default().into_iter().map(|(n, _)| n).collect(),
        };
        pairs
            .into_iter()
            .map(|(from, to)| {
                let name = copy_name(&Self::name_of(side, &to), t.copy_suffix, &taken);
                taken.insert(name.clone());
                let to = match side {
                    Side::Local => std::path::Path::new(dir).join(&name).display().to_string(),
                    Side::Remote => sftp::join(dir, &name),
                };
                (from, to)
            })
            .collect()
    }

    /// ⌘ C / ⌘ X: the items selected on `side`, kept for ⌘ V.
    pub(crate) fn take_clip(&mut self, side: Side, cut: bool) {
        let names = self.panel(side).selection();
        if !names.is_empty() {
            let paths = names.iter().map(|n| self.path_of(side, n)).collect();
            self.clip = Some(Clip { side, paths, cut });
        }
    }

    /// ⌘ V: what ⌘ C took copied into the folder `side` shows (renamed when pasted where it is), what
    /// ⌘ X took moved there; from the other side, sent across.
    pub(crate) fn paste(&mut self, side: Side, t: &Strings) {
        let Some(clip) = self.clip.clone() else { return };
        let dir = self.panel(side).path.clone();
        if clip.side == side {
            if clip.cut {
                self.clip = None;
                let from: Vec<String> = clip.paths.into_iter().filter(|p| parent_of(side, p) != dir).collect();
                if !from.is_empty() {
                    self.move_paths(side, from, &dir);
                }
            } else {
                self.copy_into(side, clip.paths, &dir, t);
            }
            return;
        }
        // From the other panel: a download or an upload, of the items still in the folder it shows.
        let shown = self.panel(clip.side).path.clone();
        let names: Vec<String> = clip.paths.iter().filter(|p| parent_of(clip.side, p) == shown).map(|p| Self::name_of(clip.side, p)).collect();
        if names.is_empty() {
            self.error = Some(t.files_clip_gone.to_owned());
            return;
        }
        self.transfer(clip.side, names, Some(dir));
    }

    /// Copies, the items whose names are `existing` where they go replaced (folders merged), or left out.
    pub(crate) fn copy_now(&mut self, side: Side, mut pairs: Vec<(String, String)>, existing: &[String], replace: bool, t: &Strings) {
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
    pub(crate) fn copy_paths(&mut self, side: Side, pairs: Vec<(String, String)>, replace: bool, t: &Strings) {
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

    pub(crate) fn rename(&mut self, side: Side, from: &str, to: &str) {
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
    pub(crate) fn count_sizes(&mut self, side: Side, names: &[String]) {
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
                    let (script, host, askpass, waker) = (size_script(&path), host.clone(), self.askpass.clone(), self.waker.clone());
                    let _ = std::thread::Builder::new().name("dir-size".into()).spawn(move || {
                        let total = exec_script(&host, askpass.as_ref(), &script).and_then(|o| {
                            let out = String::from_utf8_lossy(&o.stdout);
                            o.status.success().then(|| out.lines().last().and_then(|l| l.trim().parse().ok())).flatten().ok_or_else(String::new)
                        });
                        let _ = tx.send(total);
                        waker.request_repaint();
                    });
                    self.remote_sizing.push((path, rx));
                }
            }
            Side::Local => {
                for path in paths {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let (p, waker) = (path.clone(), self.waker.clone());
                    let _ = std::thread::Builder::new().name("dir-size".into()).spawn(move || {
                        let _ = tx.send(local_dir_size(std::path::Path::new(&p)).map_err(|e| e.to_string()));
                        waker.request_repaint();
                    });
                    self.local_sizing.push((path, rx));
                }
            }
        }
    }

    pub(crate) fn name_of(side: Side, path: &str) -> String {
        match side {
            Side::Local => std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            Side::Remote => path.trim_end_matches('/').rsplit('/').next().unwrap_or(path).to_owned(),
        }
    }

    /// Moves `names` (in the panel's folder) into folder `dir` (a path: a subfolder, or the one above);
    /// what already exists there is asked about first (unless answered for the session).
    /// Files dragged from the Finder (or another app) and dropped into `dir`: copied there on this
    /// computer, sent there on the server. Names already there: replace or skip, asked.
    pub(crate) fn import(&mut self, side: Side, paths: Vec<std::path::PathBuf>, dir: String, t: &Strings) {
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

    pub(crate) fn import_now(&mut self, side: Side, paths: Vec<std::path::PathBuf>, dir: String, overwrite: bool, t: &Strings) {
        match side {
            // In the background: a big folder doesn't freeze the window.
            Side::Local => {
                let id = self.next_id;
                self.next_id += 1;
                let (tx, rx) = std::sync::mpsc::channel();
                let waker = self.waker.clone();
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
                    waker.request_repaint();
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

    #[allow(dead_code)] // Not taken up by the GPUI interface yet.
    pub(crate) fn move_into(&mut self, side: Side, names: &[String], dir: &str) {
        let from = names.iter().map(|n| self.path_of(side, n)).collect();
        self.move_paths(side, from, dir);
    }

    /// Moves the items at paths `from` into folder `dir`, asking first when some names exist there.
    pub(crate) fn move_paths(&mut self, side: Side, from: Vec<String>, dir: &str) {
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

    pub(crate) fn move_now(&mut self, side: Side, from: Vec<String>, dir: String, overwrite: bool) {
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

    pub(crate) fn delete(&mut self, side: Side, names: &[String], t: &Strings) {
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


    /// ⌘ F: the search of the panel last clicked (its field focused if already open).
    pub(crate) fn open_search(&mut self) {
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

    pub(crate) fn open_search_on(&mut self, side: Side) {
        let panel = self.panel(side);
        panel.search = Some(Box::new(Search::new(panel.path.clone())));
        self.active = side;
    }

    pub(crate) fn close_search(&mut self, side: Side) {
        if let Some(mut search) = self.panel(side).search.take() {
            search.stop();
            if let (Some(id), Some(conn)) = (search.sftp, &self.conn) {
                conn.cancel(id);
            }
        }
    }

    /// Starts the panels' searches when due, and takes what they found.
    pub(crate) fn drive_searches(&mut self, t: &Strings) {
        let waker = self.waker.clone();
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
                Side::Local => search.start_local(hidden, &waker),
                Side::Remote => match &self.ssh_host {
                    Some(host) => search.start_remote(host, self.askpass.as_ref(), hidden, &waker),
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
    pub(crate) fn open_hit(&mut self, side: Side, hit: Hit) {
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
            self.opens.push(Open::View { remote: false, path: hit.path.clone(), name, size, follow: false });
            return;
        }
        let line = hit.line.as_ref().map(|(line, _)| (*line, self.panel(side).search.as_ref().map(|s| s.query.trim().to_owned())));
        self.open_editor(side, hit.path.clone(), name, line);
    }

    /// A hit shown in its folder, selected; the search closes.
    pub(crate) fn reveal_hit(&mut self, side: Side, hit: &Hit) {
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

    /// Answers the dialog open (its texts as typed).
    pub(crate) fn answer(&mut self, outcome: Outcome, t: &Strings) {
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
                        self.changes.push(Change::Renamed { side, from: from.clone(), to: to.to_owned() });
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
                        self.new_file(side, name);
                    }
                }
            }
            (Dialog::Delete { side, names }, _) => {
                self.delete(side, &names, t);
                self.changes.push(Change::Deleted { side, names });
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
                self.local_op(Kind::Chmod, &edit.names, move || perms::chmod_local(&paths, change, recursive, scope));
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
            (Dialog::CopyConflict { side, pairs, existing }, Outcome::KeepBoth) => {
                self.remember(Outcome::KeepBoth);
                self.copy_kept(side, pairs, &existing, t);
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
    pub(crate) fn remember(&mut self, outcome: Outcome) {
        if std::mem::take(&mut self.remember_choice) {
            let choice = match outcome {
                Outcome::Confirm => 1,
                Outcome::KeepBoth => 3,
                _ => 2,
            };
            CONFLICT_CHOICE.store(choice, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// Where a promised item goes when its name is taken.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum PromiseChoice {
    Replace,
    KeepBoth,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Outcome {
    Confirm,
    /// Conflict: transfer, but keep the existing files.
    Skip,
    /// Conflict (copies): copied under another name ("a copie.txt"), the existing ones kept.
    KeepBoth,
    Cancel,
}

/// Single quotes for sh.
pub(crate) fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Copies each `from` to its `to` on the server with cp (links copied as links, modes and dates kept).
/// What exists there: replaced if `replace` (a folder merged with a folder), else an error.
pub(crate) fn copy_script(pairs: &[(String, String)], replace: bool) -> String {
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
pub(crate) fn remove_script(paths: &[String]) -> Option<String> {
    let plain = |p: &String| p.starts_with('/') && p.split('/').skip(1).all(|part| !part.is_empty() && part != "." && part != "..");
    paths.iter().all(plain).then(|| format!("rm -rf -- {}", paths.iter().map(|p| sh_quote(p)).collect::<Vec<_>>().join(" ")))
}

/// The sh script making `out` from `names` in `dir`, on the server: Info-ZIP's zip if there, else
/// Python's zipfile; neither: exit 127 with RONNIE_NO_ZIP.
/// Runs `script` with sh on the server and waits for it. Err(NO_SHELL) if no shell ran it (an account
/// limited to SFTP).
pub(crate) fn exec_script(host: &SshHost, askpass: Option<&crate::askpass::Server>, script: &str) -> Result<std::process::Output, String> {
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
pub(crate) fn size_script(path: &str) -> String {
    let q = sh_quote(&format!("{}/", path.trim_end_matches('/')));
    format!("find {q} -maxdepth 0 -printf '' >/dev/null 2>&1 || exit 3\nfind {q} ! -type d ! -type l -printf '%s\\n' 2>/dev/null | awk '{{ s += $1 }} END {{ print s + 0 }}'")
}

pub(crate) fn zip_script(dir: &str, names: &[String], out: &str) -> String {
    // "./" first: a name starting with "-" is not an option.
    let items: Vec<String> = names.iter().map(|n| sh_quote(&format!("./{n}"))).collect();
    let (items, out_q) = (items.join(" "), sh_quote(out));
    format!(
        "cd {} || exit 1\n[ -e {out_q} ] && {{ echo \"{out} exists\" >&2; exit 1; }}\n( : > {out_q} ) 2>/dev/null && rm -f {out_q} || {{ echo RONNIE_READ_ONLY >&2; exit 126; }}\nif command -v zip >/dev/null 2>&1; then zip -rqy {out_q} {items}\nelif command -v python3 >/dev/null 2>&1; then python3 -m zipfile -c {out_q} {items}\nelse echo RONNIE_NO_ZIP >&2; exit 127; fi",
        sh_quote(dir)
    )
}

/// A zip archive, by its name.
pub(crate) fn is_zip(name: &str) -> bool {
    name.len() > 4 && name.is_char_boundary(name.len() - 4) && name[name.len() - 4..].eq_ignore_ascii_case(".zip")
}

/// Extracts `name` of `dir` into a temporary folder, then keeps its only item if its name is free in
/// `dir`, or else the folder, as `out`. With `unzip` (or Python's zipfile), which keep it inside.
pub(crate) fn unzip_script(dir: &str, name: &str, out: &str) -> String {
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
pub(crate) fn unzip_local(dir: &std::path::Path, name: &str, out: &str) -> Result<(), String> {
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

pub(crate) use crate::backup::zip_time;

/// Zips `names` of `dir` into `out` (in `dir`, which must not exist yet); links are stored as links.
pub(crate) fn zip_local(dir: &std::path::Path, names: &[String], out: &str) -> Result<(), String> {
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

/// The folder holding `path`.
pub(crate) fn parent_of(side: Side, path: &str) -> String {
    match side {
        Side::Local => std::path::Path::new(path).parent().map(|p| p.display().to_string()).unwrap_or_default(),
        Side::Remote => match path.trim_end_matches('/').rsplit_once('/') {
            Some(("", _)) => "/".to_owned(),
            Some((dir, _)) => dir.to_owned(),
            None => String::new(),
        },
    }
}

/// A free name for a copy of `name`: "a copie.txt", then "a copie 2.txt"... (the extension stays last;
/// folders and dotfiles keep their whole name first).
pub(crate) fn copy_name(name: &str, suffix: &str, taken: &HashSet<String>) -> String {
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
pub(crate) fn numbered_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    (1..).map(|n| format!("{stem} ({n}){ext}")).find(|c| !taken(c)).unwrap()
}

/// Moves a downloaded item into place, never over something there; copied when on another disk.
pub(crate) fn move_aside(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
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
pub(crate) fn copy_local_over(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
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

pub(crate) fn copy_local(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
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
pub(crate) fn drag_out_dir() -> std::path::PathBuf {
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


/// Part of a local file for the viewer: (offset, bytes, file size).
pub(crate) fn read_local_range(path: &str, offset: u64, len: u64, tail: bool) -> Result<(u64, Vec<u8>, u64), String> {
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

pub(crate) fn local_entry(entry: &std::fs::DirEntry) -> Option<Entry> {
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
pub(crate) enum FileKind {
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
    pub(crate) fn of(name: &str, is_dir: bool, mode: Option<u32>) -> Self {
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
}

/// "12,3 Mo" / "12.3 MB".
pub(crate) fn format_size(bytes: u64, t: &Strings) -> String {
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

pub(crate) fn format_time(mtime: Option<i64>) -> String {
    use chrono::TimeZone as _;
    mtime.and_then(|s| chrono::Local.timestamp_opt(s, 0).single()).map(|d| d.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

/// "drwxr-xr-x" style, with setuid / setgid / sticky shown as s / S / t / T like `ls`.
pub(crate) fn mode_string(mode: u32, is_dir: bool) -> String {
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
pub(crate) fn valid_new_name(name: &str) -> bool {
    sftp::valid_name(name) && !(cfg!(windows) && name.ends_with(['.', ' ']))
}

/// A name as shown: control characters and text-direction overrides (which could disguise
/// "fichier.txt" as something else) are replaced.
pub(crate) fn display_name(name: &str) -> String {
    name.chars().map(|c| if c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}') { '�' } else { c }).collect()
}

/// A duration as read: "45 s", "3 min 05 s", "1 h 12 min" (under a second: "< 1 s").
pub(crate) fn duration_text(secs: f64) -> String {
    let s = secs.round() as u64;
    match s {
        0 => "< 1 s".into(),
        1..=59 => format!("{s} s"),
        60..=3599 => format!("{} min {:02} s", s / 60, s % 60),
        _ => format!("{} h {:02} min", s / 3600, s % 3600 / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The arrows: from the row clicked, one down then Shift+up twice stretches from the anchor; Home
    /// and End reach the ends; nothing selected starts from the first row (the last, going up).
    #[test]
    fn arrows_move_and_stretch_the_selection() {
        let mut panel = Panel::new("/".into());
        panel.entries = ["a", "b", "c", "d"].iter().map(|n| Entry { name: (*n).into(), is_dir: false, is_link: false, size: 0, mtime: None, mode: None, owner: None }).collect();
        let picked = |p: &Panel| {
            let mut v: Vec<String> = p.selected.iter().cloned().collect();
            v.sort();
            v.join("")
        };
        assert_eq!(panel.step(1, false, true), Some(0));
        assert_eq!(picked(&panel), "a");
        panel.step(-1, false, true);
        assert_eq!(picked(&panel), "a");
        panel.selected.clear();
        assert_eq!(panel.step(-1, false, true), Some(3));
        panel.step(-1, false, true);
        assert_eq!(picked(&panel), "c");
        panel.step(-1, true, true);
        panel.step(-1, true, true);
        assert_eq!(picked(&panel), "abc");
        panel.step(1, true, true);
        assert_eq!(picked(&panel), "bc");
        assert_eq!(panel.step(isize::MAX, true, true), Some(3));
        assert_eq!(picked(&panel), "cd");
        panel.step(isize::MIN, false, true);
        assert_eq!(picked(&panel), "a");
    }

    /// A server that refuses the connection: the manager says disconnected, with ssh's reason.
    #[test]
    fn refused_connection_closes() {
        let mut host = SshHost::new();
        host.name = "Test".into();
        host.host = "127.0.0.1".into();
        host.port = Some(1);
        let mut fm = FileManager::new(&host);
        fm.connect(&Waker::default(), &host, &crate::askpass::Server::default());
        let t = crate::i18n::Lang::Fr.strings();
        let start = std::time::Instant::now();
        while matches!(fm.status, Status::Connecting) && start.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(50));
            fm.poll(t);
        }
        assert!(matches!(&fm.status, Status::Closed(reason) if !reason.is_empty()), "{:?}", std::mem::discriminant(&fm.status));
        assert!(fm.conn.is_none());
    }

    #[test]
    pub(crate) fn reads_durations() {
        assert_eq!(duration_text(0.2), "< 1 s");
        assert_eq!(duration_text(45.4), "45 s");
        assert_eq!(duration_text(185.0), "3 min 05 s");
        assert_eq!(duration_text(4320.0), "1 h 12 min");
    }


    #[test]
    pub(crate) fn formats_modes_and_sizes() {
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
    pub(crate) fn names_copies() {
        let taken: HashSet<String> = ["a copy.txt".to_owned()].into();
        assert_eq!(copy_name("a.txt", "copy", &taken), "a copy 2.txt");
        assert_eq!(copy_name("dir", "copy", &taken), "dir copy");
        assert_eq!(copy_name(".env", "copy", &taken), ".env copy");
        assert_eq!(numbered_name("a.txt", |n| n == "a (1).txt"), "a (2).txt");
        assert_eq!(numbered_name("dir", |_| false), "dir (1)");
        assert_eq!(numbered_name(".env", |_| false), ".env (1)");
    }

    #[test]
    pub(crate) fn knows_file_kinds() {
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
    pub(crate) fn zips_here_and_on_a_server() {
        let base = std::env::temp_dir().join(format!("ronnie-files-zip-{}", std::process::id()));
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
    pub(crate) fn extracts_here_and_on_a_server() {
        let base = std::env::temp_dir().join(format!("ronnie-files-unzip-{}", std::process::id()));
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
    pub(crate) fn copies_and_deletes_with_server_commands() {
        let base = std::env::temp_dir().join(format!("ronnie-files-sh-{}", std::process::id()));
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

