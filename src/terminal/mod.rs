pub(crate) mod links;
pub mod boxdraw;
mod osc;
mod pty;
pub use pty::finish_ending;

use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event as TermEvent, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config as TermConfig, TermMode};
use alacritty_terminal::vte::ansi::{Color, NamedColor, Processor};
use alacritty_terminal::Term;
use anyhow::Result;
use ecolor::Color32;

use crate::waker::Waker;

pub use links::open as open_url;
pub use osc::Finished;

use crate::theme::Theme;

/// Inner padding between the pane border and the character grid.
pub const PADDING: f32 = 8.0;

/// How long a looked-up working directory is reused before asking the OS again.
/// How often the foreground program and the local server URLs are looked up again.
const ACTIVITY_TTL: Duration = Duration::from_secs(1);
/// Scrollback of terminals created from now on (Settings > General), in lines.
static SCROLLBACK: AtomicUsize = AtomicUsize::new(10_000);

/// Sets the scrollback of new terminals; existing ones are updated with `set_scrollback`.
pub fn set_default_scrollback(lines: usize) {
    SCROLLBACK.store(lines, Ordering::Relaxed);
}

/// Most occurrences kept by the text search.
const FIND_LIMIT: usize = 5000;
/// While output streams in, the text search is redone at most this often.
const FIND_REFRESH: Duration = Duration::from_millis(250);
/// Rows of output (scrollback included) searched for local server URLs. Found URLs are kept while the
/// program runs, so only the recent output needs searching.
const URL_SCAN_ROWS: usize = 500;

/// Where the bytes of a terminal come from and go to (local shell, SSH channel...).
pub trait Backend: Send {
    fn write(&mut self, data: &[u8]);
    fn resize(&mut self, cols: u16, rows: u16, cell_w: u16, cell_h: u16);
    /// Current working directory of the session, when it can be known.
    fn cwd(&self) -> Option<PathBuf> {
        None
    }
    /// Process id of the program started (the shell, or ssh).
    fn pid(&self) -> Option<u32> {
        None
    }
    /// Name of the program in the foreground when it isn't the one started (the shell): something
    /// that closing the terminal would interrupt.
    fn foreground(&self) -> Option<String> {
        None
    }
}

#[derive(Clone)]
pub(crate) struct Listener {
    tx: Sender<TermEvent>,
    waker: Waker,
}

impl EventListener for Listener {
    fn send_event(&self, event: TermEvent) {
        let _ = self.tx.send(event);
        self.waker.request_repaint();
    }
}

#[derive(Clone, Copy)]
pub(crate) struct GridSize {
    pub(crate) cols: usize,
    pub(crate) rows: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Occurrences of a searched text, and the one shown.
pub(crate) struct Find {
    query: String,
    pub(crate) matches: Vec<Vec<Point>>,
    /// Index of the current occurrence in `matches` (top to bottom).
    pub(crate) current: usize,
    /// `output_seq` when searched: new output moves lines, the search is then redone.
    seq: u64,
    /// When it was last searched: streaming output redoes it at most every FIND_REFRESH.
    at: Instant,
}

/// What a terminal is busy with, refreshed at most every `ACTIVITY_TTL`.
#[derive(Default)]
pub(crate) struct Activity {
    checked: Option<Instant>,
    /// `output_seq` at the last check.
    checked_seq: u64,
    /// `output_seq` when the URLs were last searched.
    scanned: u64,
    pub(crate) program: Option<String>,
    urls: Vec<links::LocalUrl>,
    /// Shells without command marks: when the foreground program was first seen, and its name.
    started: Option<(Instant, String)>,
    /// Shells without command marks: programs seen ending.
    finished: Vec<Finished>,
}

/// One terminal session: the emulator state plus the process/connection feeding it.
pub struct Terminal {
    /// Tells this terminal apart (keyboard focus).
    pub(crate) id: u64,
    pub(crate) term: Arc<FairMutex<Term<Listener>>>,
    pub(crate) backend: Box<dyn Backend>,
    pub(crate) events: Receiver<TermEvent>,
    pub(crate) exited: Arc<AtomicBool>,
    /// What the shell reported through its integration sequences (directory, command marks).
    pub(crate) shell: Arc<Mutex<osc::Shell>>,
    /// The program has written something (an ssh session still connecting hasn't).
    pub(crate) received: Arc<AtomicBool>,
    /// The grid got the pane's real size (the shell's first output waits for it).
    sized: Arc<AtomicBool>,
    /// The grid's size changed at this time, not yet told to the program.
    resize_due: Option<Instant>,
    /// Bumped by the reader thread on each chunk of output, to rescan only when something changed.
    pub(crate) output_seq: Arc<AtomicU64>,
    /// Shown on screen (in the active tab): its output redraws the window right away.
    pub(crate) visible: Arc<AtomicBool>,
    pub(crate) activity: Activity,
    pub(crate) title: Option<String>,
    pub(crate) size: GridSize,
    /// Size of a character cell (width, height) on screen, as drawn last frame.
    pub(crate) cell: [f32; 2],
    pub(crate) scroll_acc: f32,
    /// Lines to scroll while a selection is dragged near the top or bottom edge (the fraction kept).
    pub(crate) drag_scroll: f32,
    pub(crate) mouse_down: bool,
    /// Where a plain click went down: a selection starts there once the pointer moves.
    pub(crate) pending_select: Option<(Point, Side)>,
    /// Link under the pointer, underlined and opened on click.
    pub(crate) hover_link: Option<links::Link>,
    /// A clicked link that needs the user's confirmation before opening (see `links::is_safe`).
    pub(crate) link_request: Option<String>,
    /// Multi-line paste waiting for confirmation (the program doesn't use bracketed paste).
    pub(crate) pending_paste: Option<String>,
    /// An SSH session (set by the app): pasted images are sent to the server, asked with `wants_upload`.
    pub remote: bool,
    pub(crate) wants_upload: bool,
    /// Programs may set the clipboard (OSC 52), e.g. vim or tmux over SSH.
    pub(crate) allow_clipboard: bool,
    /// What a program handling the mouse itself (Claude Code) put on the clipboard: its own selection,
    /// which the terminal doesn't see. Copied by the menu and ⌘ C; forgotten on a click or a key.
    pub(crate) program_copy: Option<String>,
    /// Text search in the output (Cmd+F), highlighted on screen.
    pub(crate) find: Option<Find>,
    /// Where the grid was drawn last frame, to place things next to the cursor.
    pub(crate) grid_origin: [f32; 2],
    /// A flash of the pane's edges (a command failed...): its color and when it began.
    pub(crate) flash: Option<(Color32, Instant)>,
    /// When the bell last rang (the Open space theme's « T'as 5 minutes ? »).
    pub bell_at: Option<Instant>,
    /// A shell on this machine (not ssh): the directory it reports is a local one.
    pub(crate) local_shell: bool,
    /// Its RONNIE_PANE: Claude Code's hooks name the pane with it (see `claude::Event`).
    pub(crate) token: Option<String>,
    /// Wakes the window up (new output, a delay to wait).
    pub(crate) waker: Waker,
    /// When the program was started.
    pub(crate) started: Instant,
}

impl Terminal {
    /// Starts `launch` (the user's shell if none) in a local pseudo-terminal.
    /// A shell keeps its command history in `history` (ignored for other programs).
    /// `restore`: what the terminal showed last time (see `dump`), shown again before the program starts.
    pub fn local(waker: &Waker, cwd: Option<&Path>, launch: Option<&crate::ssh::Launch>, history: Option<&Path>, restore: Option<&[u8]>) -> Result<Self> {
        let size = GridSize { cols: 80, rows: 24 };
        let token = uuid::Uuid::new_v4().to_string();
        let env = crate::claude::pane_env(&token);
        let (backend, reader) = pty::LocalPty::spawn(size.cols as u16, size.rows as u16, cwd, launch, history, &env)?;
        let mut term = Self::start(waker, Box::new(backend), reader, size, restore);
        term.local_shell = launch.is_none();
        term.token = Some(token);
        Ok(term)
    }

    fn start(waker: &Waker, backend: Box<dyn Backend>, mut reader: Box<dyn Read + Send>, size: GridSize, restore: Option<&[u8]>) -> Self {
        let (tx, events) = mpsc::channel();
        let listener = Listener { tx, waker: waker.clone() };
        let config = TermConfig { scrolling_history: SCROLLBACK.load(Ordering::Relaxed), ..TermConfig::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener)));
        if let Some(bytes) = restore {
            // Lines are reflowed when the pane gets its real size.
            let mut parser: Processor = Processor::new();
            parser.advance(&mut *term.lock(), bytes);
        }
        let exited = Arc::new(AtomicBool::new(false));
        let shell = Arc::new(Mutex::new(osc::Shell::default()));
        let received = Arc::new(AtomicBool::new(false));
        let output_seq = Arc::new(AtomicU64::new(0));
        let visible = Arc::new(AtomicBool::new(true));
        let sized = Arc::new(AtomicBool::new(false));

        {
            let sized = sized.clone();
            let term = term.clone();
            let exited = exited.clone();
            let shell = shell.clone();
            let received = received.clone();
            let output_seq = output_seq.clone();
            let visible = visible.clone();
            let ctx = waker.clone();
            thread::Builder::new()
                .name("pty-reader".into())
                .spawn(move || {
                    let mut parser: Processor = Processor::new();
                    let mut scanner = osc::Scanner::default();
                    let mut buf = vec![0u8; 1 << 16];
                    loop {
                        match reader.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                // The first prompt drawn at the pane's real width, not at 80 columns then
                                // reflowed (it mixed with the restored lines). A pane never shown goes on
                                // after a while, so as not to hold a program's output.
                                let waited = Instant::now();
                                while !sized.load(Ordering::Relaxed) && waited.elapsed() < Duration::from_secs(2) {
                                    thread::sleep(Duration::from_millis(10));
                                }
                                sized.store(true, Ordering::Relaxed);
                                received.store(true, Ordering::Relaxed);
                                output_seq.fetch_add(1, Ordering::Relaxed);
                                if let Ok(mut shell) = shell.lock() {
                                    scanner.scan(&buf[..n], &mut shell);
                                }
                                parser.advance(&mut *term.lock(), &buf[..n]);
                                // A hidden pane (other tab) needn't redraw the window at the pace of its
                                // output: its badge and title catch up twice a second.
                                if visible.load(Ordering::Relaxed) {
                                    ctx.request_repaint();
                                } else {
                                    ctx.request_repaint_after(Duration::from_millis(500));
                                }
                            }
                            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                            Err(_) => break,
                        }
                    }
                    exited.store(true, Ordering::Relaxed);
                    ctx.request_repaint();
                })
                .expect("spawn reader thread");
        }

        Self {
            id: Arc::as_ptr(&term) as usize as u64,
            term,
            backend,
            events,
            exited,
            shell,
            received,
            sized,
            resize_due: None,
            output_seq,
            visible,
            activity: Activity::default(),
            title: None,
            size,
            cell: [8.0, 16.0],
            scroll_acc: 0.0,
            drag_scroll: 0.0,
            mouse_down: false,
            pending_select: None,
            hover_link: None,
            find: None,
            link_request: None,
            pending_paste: None,
            remote: false,
            wants_upload: false,
            allow_clipboard: true,
            program_copy: None,
            grid_origin: [0.0, 0.0],
            flash: None,
            bell_at: None,
            local_shell: false,
            token: None,
            waker: waker.clone(),
            started: Instant::now(),
        }
    }

    /// Bumped by every output (to tell whether the screen changed).
    pub fn output_seq(&self) -> u64 {
        self.output_seq.load(Ordering::Relaxed)
    }

    /// What the terminal shows, history included (the last `max_lines` lines), as text with its colors,
    /// to show it again next time. The line being typed at the prompt is left out. None while a
    /// full-screen program (vim, htop...) has the screen.
    pub fn dump(&self, max_lines: usize) -> Option<Vec<u8>> {
        let term = self.term.lock();
        (!term.mode().contains(TermMode::ALT_SCREEN)).then(|| dump_term(&term, max_lines))
    }

    /// Title set by the running program (OSC 0/2), if any.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn cwd(&self) -> Option<PathBuf> {
        self.backend.cwd().or_else(|| self.shell_cwd())
    }

    /// Windows, where another process's directory can't be read: the one the local shell reports
    /// (OSC 7, sent by Ronnie's PowerShell integration).
    fn shell_cwd(&self) -> Option<PathBuf> {
        if !cfg!(windows) || !self.local_shell {
            return None;
        }
        let path = self.shell.lock().ok()?.cwd.clone()?;
        Some(PathBuf::from(osc::windows_path(&path)))
    }

    /// Refreshes the foreground program and the local servers it announced (dropped once it stops).
    fn refresh_activity(&mut self) {
        // Only after new output (a program starting echoes its command line, one ending prints the
        // prompt), at most every ACTIVITY_TTL: idle terminals cost nothing and wake nothing up.
        let (now, seq) = (Instant::now(), self.output_seq.load(Ordering::Relaxed));
        if self.activity.checked.is_some() && self.activity.checked_seq == seq {
            return;
        }
        if let Some(at) = self.activity.checked.filter(|at| now.duration_since(*at) < ACTIVITY_TTL) {
            self.waker.request_repaint_after(ACTIVITY_TTL - now.duration_since(at));
            return;
        }
        self.activity.checked = Some(now);
        self.activity.checked_seq = seq;
        let program = self.foreground();
        // Shells without command marks: a program starting then giving the terminal back to the shell.
        match (&self.activity.started, &program) {
            (None, Some(name)) => self.activity.started = Some((now, name.clone())),
            (Some(_), None) => {
                let (start, name) = self.activity.started.take().expect("matched");
                if !self.shell.lock().is_ok_and(|s| s.integrated) {
                    self.activity.finished.push(Finished { command: Some(name), code: None, duration: start.elapsed() });
                }
            }
            _ => {}
        }
        self.activity.program = program;
        if self.activity.program.is_none() {
            self.activity.urls.clear();
            return;
        }
        let seq = self.output_seq.load(Ordering::Relaxed);
        if seq != self.activity.scanned {
            self.activity.scanned = seq;
            // Only the latest one: a server restarted on another port (the first one taken) would
            // otherwise leave its old address behind.
            if let Some(url) = links::local_urls(&self.term.lock(), URL_SCAN_ROWS).pop() {
                self.activity.urls = vec![url];
            }
        }
    }

    /// Foreground program (cached), for the live badge.
    pub fn live_program(&mut self) -> Option<&str> {
        self.refresh_activity();
        self.activity.program.as_deref()
    }

    /// Local servers announced by the running program, oldest first (cached).
    pub fn local_urls(&mut self) -> &[links::LocalUrl] {
        self.refresh_activity();
        &self.activity.urls
    }

    /// Commands that ended since last asked: from the shell's marks when it sends them (exit status
    /// included), otherwise from the foreground program giving the terminal back to the shell.
    pub fn take_finished(&mut self) -> Vec<Finished> {
        self.refresh_activity();
        let mut finished = std::mem::take(&mut self.activity.finished);
        if let Ok(mut shell) = self.shell.lock() {
            finished.append(&mut shell.finished);
        }
        finished
    }

    /// At a local prompt: the line typed left of the cursor, and whether the cursor is at its end (sent
    /// by Ronnie's zsh; with bash, read after the prompt on the screen).
    pub fn typed_input(&self) -> Option<(String, bool)> {
        let shell = self.shell.lock().ok()?;
        if shell.reports_input {
            return shell.input.clone();
        }
        drop(shell);
        // A shell that doesn't tell (bash): read after its prompt on the screen.
        self.guess_prompt_input()
    }

    /// Working directory reported by the shell itself (OSC 7), or shown in the title as `user@host: path`.
    /// For an SSH pane it is a path on the server, possibly starting with `~`.
    pub fn reported_cwd(&self) -> Option<String> {
        let reported = self.shell.lock().ok().and_then(|s| s.cwd.clone());
        reported.or_else(|| self.title.as_deref().and_then(osc::title_path).map(str::to_owned))
    }

    /// The runs of Claude Code that ended on the server since last asked (see `app::sshclaude`).
    pub fn take_claude_done(&self) -> Vec<String> {
        self.shell.lock().map(|mut s| std::mem::take(&mut s.claude_done)).unwrap_or_default()
    }

    /// Process id of the program started in the pane (the shell, or ssh).
    pub fn pid(&self) -> Option<u32> {
        self.backend.pid()
    }

    /// Program running in the foreground instead of the shell (`npm`, `vim`...), if any.
    pub fn foreground(&self) -> Option<String> {
        if self.has_exited() { None } else { self.backend.foreground() }
    }


    /// Whether the program has written anything yet.
    pub fn has_output(&self) -> bool {
        self.received.load(Ordering::Relaxed)
    }

    pub fn has_exited(&self) -> bool {
        self.exited.load(Ordering::Relaxed)
    }

    /// Windows: a local shell still silent after `after`, its pseudo console having sent only escape
    /// sequences. PowerShell sometimes hangs like that when a restored tab starts (keys then do
    /// nothing), while a new one in its place starts fine. With what came out, for the log.
    /// Silent but not for that long yet: looked at again then.
    pub fn stalled(&self, after: Duration) -> Option<String> {
        if !cfg!(windows) || !self.local_shell || self.has_exited() {
            return None;
        }
        let shell = self.shell.lock().ok()?;
        if shell.printed || shell.integrated {
            return None;
        }
        let waited = self.started.elapsed();
        if waited < after {
            self.waker.request_repaint_after(after - waited);
            return None;
        }
        Some(shell.head.escape_ascii().to_string())
    }

    /// Ready for commands typed for the user: the shell shows its prompt (marked by Ronnie's zsh and
    /// bash, else seen on the screen), not asking for a password. A local shell with a prompt too
    /// unusual to be seen gets them after a few seconds.
    pub fn ready_for_commands(&self, waited: Duration, local: bool) -> bool {
        if !self.has_output() || self.has_exited() || self.awaits_password() {
            return false;
        }
        if let Ok(shell) = self.shell.lock()
            && shell.integrated
            && (shell.at_prompt || local)
        {
            return shell.at_prompt;
        }
        // A server's shell: marks seen once (a program that sent some, Claude Code…) don't mean its
        // prompt sends them, so the usual prompt on screen also counts.
        self.guess_prompt_input().is_some_and(|(typed, _)| typed.is_empty()) || (local && waited > Duration::from_secs(3))
    }

    /// Types text as if the user did (snaps the view to the bottom).
    pub fn type_text(&mut self, text: &str) {
        self.write_user(text.as_bytes());
    }

    /// Whether the program is waiting for a password: the text before the cursor looks like
    /// "[sudo] password for bob:", "Password:", "Mot de passe :"...
    pub fn awaits_password(&self) -> bool {
        let term = self.term.lock();
        if term.grid().display_offset() != 0 {
            return false;
        }
        let cursor = term.grid().cursor.point;
        let row = &term.grid()[cursor.line];
        let line: String = (0..cursor.column.0.min(self.size.cols)).map(|c| row[Column(c)].c).collect();
        looks_like_password_prompt(&line)
    }

    /// Without shell integration (a server's shell): what is typed after a usual prompt on the cursor's
    /// line ("user@host:dir# ", "user@host ~ $ "...), and whether the cursor is at its end.
    pub fn guess_prompt_input(&self) -> Option<(String, bool)> {
        let term = self.term.lock();
        let grid = term.grid();
        if grid.display_offset() != 0 || term.mode().contains(TermMode::ALT_SCREEN) {
            return None;
        }
        let cursor = grid.cursor.point;
        let row = &grid[cursor.line];
        let cols = grid.columns();
        let left: String = (0..cursor.column.0.min(cols)).map(|c| row[Column(c)].c).collect();
        let end = (cursor.column.0..cols).all(|c| row[Column(c)].c == ' ');
        prompt_input(&left).map(|typed| (typed.to_owned(), end))
    }

    /// Scrolled back into the history (the prompt is not on screen as usual).
    pub fn scrolled_back(&self) -> bool {
        self.term.lock().grid().display_offset() != 0
    }

    /// Text currently selected with the mouse, if any.
    /// Whether text is selected (cheap, unlike building the selected text).
    pub fn has_selection(&self) -> bool {
        self.term.lock().selection.as_ref().is_some_and(|s| !s.is_empty()) || self.program_copy.is_some()
    }

    /// Keeps up to `lines` lines above the screen.
    pub fn set_scrollback(&self, lines: usize) {
        self.term.lock().set_options(TermConfig { scrolling_history: lines, ..TermConfig::default() });
    }

    pub fn set_allow_clipboard(&mut self, allow: bool) {
        self.allow_clipboard = allow;
    }

    pub fn set_visible(&self, visible: bool) {
        self.visible.store(visible, Ordering::Relaxed);
    }

    pub fn selection_text(&self) -> Option<String> {
        self.term.lock().selection_to_string().filter(|s| !s.is_empty()).or_else(|| self.program_copy.clone())
    }

    /// Pastes as if typed, honoring bracketed paste mode.
    pub fn paste_text(&mut self, text: &str) {
        let mode = *self.term.lock().mode();
        self.paste(text, mode);
    }

    /// The clipboard holds an image, no text: the key programs read it with themselves (Claude Code:
    /// Alt+V on Windows, Ctrl+V elsewhere).
    /// Over SSH, the program reads the server's clipboard, not this one: the image (or files) is
    /// sent to the server instead (see `take_upload`).
    pub fn paste_image(&mut self) {
        if self.remote {
            self.wants_upload = true;
            return;
        }
        self.write_user(if cfg!(windows) { b"\x1bv" } else { b"\x16" });
    }

    /// An image or files pasted in an SSH session, to send to the server (taken once).
    pub fn take_upload(&mut self) -> bool {
        std::mem::take(&mut self.wants_upload)
    }

    /// A clicked link waiting for confirmation, taken once.
    pub fn take_link_request(&mut self) -> Option<String> {
        self.link_request.take()
    }

    /// Searches `query` in the output and shows the most recent occurrence. Returns (current, total).
    pub fn find(&mut self, query: &str) -> (usize, usize) {
        let matches = links::find_text(&self.term.lock(), query, FIND_LIMIT);
        let current = matches.len().saturating_sub(1);
        self.find = Some(Find { query: query.to_owned(), matches, current, seq: self.output_seq.load(Ordering::Relaxed), at: Instant::now() });
        self.reveal_find();
        self.find_status()
    }

    /// Moves to the previous (`older`, upward) or next occurrence, wrapping around.
    pub fn find_step(&mut self, older: bool) {
        let Some(find) = &mut self.find else { return };
        let n = find.matches.len();
        if n == 0 {
            return;
        }
        find.current = if older { (find.current + n - 1) % n } else { (find.current + 1) % n };
        self.reveal_find();
    }

    /// (1-based current occurrence, total); (0, 0) without any.
    pub fn find_status(&self) -> (usize, usize) {
        match &self.find {
            Some(f) if !f.matches.is_empty() => (f.current + 1, f.matches.len()),
            _ => (0, 0),
        }
    }

    pub fn clear_find(&mut self) {
        self.find = None;
    }

    /// Scrolls so that the current occurrence is on screen.
    fn reveal_find(&mut self) {
        let Some(line) = self.find.as_ref().and_then(|f| f.matches.get(f.current)).and_then(|m| m.first()).map(|p| p.line.0) else { return };
        let mut term = self.term.lock();
        let offset = term.grid().display_offset() as i32;
        let rows = self.size.rows as i32;
        if line >= -offset && line < rows - offset {
            return;
        }
        let history = term.grid().history_size() as i32;
        let target = (rows / 2 - line).clamp(0, history);
        term.scroll_display(Scroll::Delta(target - offset));
    }

    /// Redoes the search after new output (lines moved), staying on the same occurrence counted from
    /// the most recent one.
    pub(crate) fn refresh_find(&mut self) {
        let seq = self.output_seq.load(Ordering::Relaxed);
        let Some(find) = &self.find else { return };
        if find.seq == seq {
            return;
        }
        // A log streaming in would otherwise rescan the whole scrollback on every frame.
        let age = find.at.elapsed();
        if age < FIND_REFRESH {
            self.waker.request_repaint_after(FIND_REFRESH - age);
            return;
        }
        let from_end = find.matches.len().saturating_sub(find.current + 1);
        let query = find.query.clone();
        let matches = links::find_text(&self.term.lock(), &query, FIND_LIMIT);
        let current = matches.len().saturating_sub(1 + from_end);
        self.find = Some(Find { query, matches, current, seq, at: Instant::now() });
    }

    /// Clears the screen and the scrollback (Cmd+K). An idle shell is asked to redraw its prompt;
    /// a running program is left alone.
    pub fn clear(&mut self) {
        use alacritty_terminal::vte::ansi::{ClearMode, Handler};
        let idle = self.foreground().is_none();
        {
            let mut term = self.term.lock();
            term.grid_mut().clear_history();
            if !idle {
                term.clear_screen(ClearMode::All);
            }
        }
        if idle {
            // Ctrl+L: the shell clears the screen and prints its prompt again.
            self.write(b"\x0c");
        }
    }

    pub(crate) fn write(&mut self, data: &[u8]) {
        self.backend.write(data);
    }

    /// Writes user input: also snaps the view back to the bottom and drops the selection.
    pub(crate) fn write_user(&mut self, data: &[u8]) {
        {
            let mut term = self.term.lock();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        self.program_copy = None;
        self.write(data);
    }

    /// Handles what the emulator reported: titles, replies to programs, the bell, and text programs put
    /// on the clipboard (OSC 52), handed to `copy`.
    pub fn process_events(&mut self, theme: &Theme, copy: &mut dyn FnMut(String)) {
        let allow_clipboard = self.allow_clipboard;
        while let Ok(event) = self.events.try_recv() {
            match event {
                TermEvent::Title(t) => self.title = Some(t),
                TermEvent::ResetTitle => self.title = None,
                TermEvent::PtyWrite(s) => self.write(s.as_bytes()),
                TermEvent::ClipboardStore(_, text) => {
                    if self.term.lock().mode().intersects(TermMode::MOUSE_MODE) {
                        self.program_copy = Some(text.clone()).filter(|t| !t.is_empty());
                    }
                    if allow_clipboard {
                        copy(text);
                    }
                }
                TermEvent::ColorRequest(index, fmt) => {
                    let color = match index {
                        256 => Color::Named(NamedColor::Foreground),
                        257 => Color::Named(NamedColor::Background),
                        258 => Color::Named(NamedColor::Cursor),
                        i => Color::Indexed(i.min(255) as u8),
                    };
                    let c = theme.resolve(color, self.term.lock().colors());
                    let reply = fmt(alacritty_terminal::vte::ansi::Rgb { r: c.r(), g: c.g(), b: c.b() });
                    self.write(reply.as_bytes());
                }
                TermEvent::TextAreaSizeRequest(fmt) => {
                    let reply = fmt(self.window_size());
                    self.write(reply.as_bytes());
                }
                TermEvent::Exit | TermEvent::ChildExit(_) => self.exited.store(true, Ordering::Relaxed),
                TermEvent::Bell if theme.metal => self.flash(theme.accent),
                // Jurassic Park: the alarm, in red.
                TermEvent::Bell if theme.jurassic => self.flash(theme.ansi[1]),
                // Hyperspace: a red blade.
                TermEvent::Bell if theme.hyperspace || theme.thrones => self.flash(theme.ansi[1]),
                // Stranger Things: the sky's red.
                TermEvent::Bell if theme.stranger => self.flash(theme.accent),
                // Wall Street: the quotes' amber.
                TermEvent::Bell if theme.wallstreet => self.flash(theme.cursor),
                // Open space: a post-it yellow, and someone asking for 5 minutes.
                TermEvent::Bell if theme.office => {
                    self.flash(theme.ansi[11]);
                    self.bell_at = Some(Instant::now());
                }
                _ => {}
            }
        }
    }

    /// Makes the pane's edges flash in `color` (see `flash_level`).
    /// Claude Code's hooks name this pane with it (local panes only).
    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    pub fn flash(&mut self, color: Color32) {
        self.flash = Some((color, Instant::now()));
    }

    /// The flash under way: its color and how strong it still is (1 at its start, then fading out).
    pub fn flash_level(&mut self) -> Option<(Color32, f32)> {
        const LENGTH: f32 = 0.7;
        let (color, at) = self.flash?;
        let k = 1.0 - at.elapsed().as_secs_f32() / LENGTH;
        if k <= 0.0 {
            self.flash = None;
            return None;
        }
        Some((color, k * k))
    }

    fn window_size(&self) -> WindowSize {
        WindowSize {
            num_lines: self.size.rows as u16,
            num_cols: self.size.cols as u16,
            cell_width: self.cell[0] as u16,
            cell_height: self.cell[1] as u16,
        }
    }

    pub(crate) fn paste(&mut self, text: &str, mode: TermMode) {
        if mode.contains(TermMode::BRACKETED_PASTE) {
            let clean = text.replace('\x1b', "");
            self.write_user(format!("\x1b[200~{clean}\x1b[201~").as_bytes());
        } else if text.trim_end_matches(['\r', '\n']).contains(['\r', '\n']) {
            // Without bracketed paste, each line would run as it arrives: ask first (see App).
            self.pending_paste = Some(text.to_owned());
        } else {
            self.write_user(text.replace("\r\n", "\r").replace('\n', "\r").as_bytes());
        }
    }

    /// Multi-line text waiting for "Paste N lines?" confirmation, taken once.
    pub fn take_pending_paste(&mut self) -> Option<String> {
        self.pending_paste.take()
    }

    /// Pastes confirmed multi-line text, each line typed as if Enter followed it.
    pub fn paste_confirmed(&mut self, text: &str) {
        self.write_user(text.replace("\r\n", "\r").replace('\n', "\r").as_bytes());
    }

    /// Fits the grid in an area of `width` × `height` with cells of `cell` (width, height): the
    /// program is told when its rows or columns change.
    pub fn resize_grid(&mut self, width: f32, height: f32, cell: [f32; 2]) {
        let cols = ((width / cell[0]).floor() as usize).max(2);
        let rows = ((height / cell[1]).floor() as usize).max(1);
        // A pane squeezed for a moment (being laid out, a split opening): the lines would be reflowed
        // into a few columns and the shell's prompt redrawn there, leaving pieces of it behind.
        if cols < MIN_COLS || rows < MIN_ROWS {
            return;
        }
        let first = !self.sized.swap(true, Ordering::Relaxed);
        if cols == self.size.cols && rows == self.size.rows && cell == self.cell {
            // The size settled: the program is told now.
            if self.resize_due.is_some_and(|at| at.elapsed() >= RESIZE_SETTLE) {
                self.resize_due = None;
                self.backend.resize(cols as u16, rows as u16, cell[0] as u16, cell[1] as u16);
            }
            return;
        }
        self.size = GridSize { cols, rows };
        self.cell = cell;
        self.term.lock().resize(self.size);
        // While panes are being dragged, the grid follows at once but the program (a shell, over SSH
        // above all) is told only once the size stays: told at each step, it redrew for widths already
        // gone, its answers landing in lines reflowed since, and the text came out doubled.
        if first {
            self.backend.resize(cols as u16, rows as u16, cell[0] as u16, cell[1] as u16);
        } else {
            self.resize_due = Some(Instant::now());
            self.waker.request_repaint_after(RESIZE_SETTLE + Duration::from_millis(10));
        }
    }

    /// Columns and rows of the grid.
    pub fn grid_size(&self) -> (usize, usize) {
        (self.size.cols, self.size.rows)
    }

    /// Where the grid was drawn (its top left corner on screen), to map the pointer to cells.
    pub fn set_grid_origin(&mut self, origin: [f32; 2]) {
        self.grid_origin = origin;
    }

    /// The cell under a position on screen (scrolled back by `display_offset` lines), and which half
    /// of it.
    pub fn cell_at(&self, pos: [f32; 2], display_offset: usize) -> (Point, Side) {
        let (x, y) = (pos[0] - self.grid_origin[0], pos[1] - self.grid_origin[1]);
        let col_f = (x / self.cell[0]).max(0.0);
        let col = (col_f as usize).min(self.size.cols - 1);
        let row = ((y / self.cell[1]).max(0.0) as usize).min(self.size.rows - 1);
        let side = if col_f.fract() > 0.5 { Side::Right } else { Side::Left };
        (Point::new(Line(row as i32 - display_offset as i32), Column(col)), side)
    }


    /// The wheel turned by `lines` (positive: up, fractions kept for the next turn), the pointer at
    /// `pos`: the program gets it (mouse reports, or arrows in a full-screen program), or the view
    /// scrolls through the history.
    pub fn wheel(&mut self, lines: f32, pos: [f32; 2], shift: bool) {
        self.scroll_acc += lines;
        let lines = self.scroll_acc.trunc() as i32;
        if lines == 0 {
            return;
        }
        self.scroll_acc -= lines as f32;
        let mode = *self.term.lock().mode();
        if mode.intersects(TermMode::MOUSE_MODE) && !shift {
            let (point, _) = self.cell_at(pos, 0);
            let button = if lines > 0 { 64 } else { 65 };
            for _ in 0..lines.abs() {
                self.report_mouse(mode, button, point, true);
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let seq = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
                (true, true) => "\x1bOA",
                (true, false) => "\x1b[A",
                (false, true) => "\x1bOB",
                (false, false) => "\x1b[B",
            };
            self.write(seq.repeat(lines.unsigned_abs() as usize).as_bytes());
        } else {
            self.term.lock().scroll_display(Scroll::Delta(lines));
        }
    }

    /// The main button pressed at `pos` (`clicks`: 1, 2 for a word, 3 for the line), released, or the
    /// pointer moved with it held: reported to a program reading the mouse, a selection otherwise.
    pub fn pointer_press(&mut self, pos: [f32; 2], clicks: usize, shift: bool) {
        let mode = *self.term.lock().mode();
        if mode.intersects(TermMode::MOUSE_MODE) && !shift {
            let (point, _) = self.cell_at(pos, 0);
            self.program_copy = None;
            self.mouse_down = true;
            self.report_mouse(mode, 0, point, true);
            return;
        }
        self.mouse_down = true;
        self.drag_scroll = 0.0;
        let offset = self.term.lock().grid().display_offset();
        let (point, side) = self.cell_at(pos, offset);
        let ty = match clicks {
            2 => SelectionType::Semantic,
            3.. => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        let mut term = self.term.lock();
        term.selection = (clicks >= 2 || shift).then(|| Selection::new(ty, point, side));
        // A plain click starts a selection only once the pointer moves (see `pointer_drag`).
        if clicks < 2 && !shift {
            self.pending_select = Some((point, side));
        }
    }

    /// The pointer moved with the main button held. `dt`: seconds since the last move, to scroll at
    /// an even pace when it is above or below the grid. Returns whether it keeps scrolling (the
    /// pointer past an edge: call again even if it doesn't move).
    pub fn pointer_drag(&mut self, pos: [f32; 2], dt: f32, shift: bool) -> bool {
        if !self.mouse_down {
            return false;
        }
        let mode = *self.term.lock().mode();
        if mode.intersects(TermMode::MOUSE_MODE) && !shift {
            if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) {
                let (point, _) = self.cell_at(pos, 0);
                self.report_mouse(mode, 32, point, true);
            }
            return false;
        }
        if let Some((point, side)) = self.pending_select.take() {
            self.term.lock().selection = Some(Selection::new(SelectionType::Simple, point, side));
        }
        // Near the top or bottom edge (or past it): the view scrolls, faster the closer or further.
        let edge = self.cell[1] * 1.5;
        let (top, bottom) = (self.grid_origin[1] + edge, self.grid_origin[1] + self.size.rows as f32 * self.cell[1] - edge);
        let y = pos[1];
        let past = if y < top { (top - y) / self.cell[1] } else if y > bottom { (bottom - y) / self.cell[1] } else { 0.0 };
        let mut term = self.term.lock();
        if past != 0.0 {
            self.drag_scroll += past.signum() * (6.0 + past.abs() * 10.0).min(120.0) * dt.min(0.1);
            let lines = self.drag_scroll.trunc() as i32;
            if lines != 0 {
                self.drag_scroll -= lines as f32;
                term.scroll_display(Scroll::Delta(lines));
            }
        }
        let offset = term.grid().display_offset();
        drop(term);
        let (point, side) = self.cell_at(pos, offset);
        if let Some(sel) = self.term.lock().selection.as_mut() {
            sel.update(point, side);
        }
        past != 0.0
    }

    pub fn pointer_release(&mut self, pos: [f32; 2], shift: bool) {
        if !std::mem::take(&mut self.mouse_down) {
            return;
        }
        let mode = *self.term.lock().mode();
        if mode.intersects(TermMode::MOUSE_MODE) && !shift {
            let (point, _) = self.cell_at(pos, 0);
            self.report_mouse(mode, 0, point, false);
            return;
        }
        // A click without moving: no selection.
        if self.pending_select.take().is_some() {
            self.term.lock().selection = None;
        }
    }

    /// Middle click: pastes the clipboard (`clipboard`), or the selection when it is empty.
    pub fn middle_click(&mut self, clipboard: Option<String>) {
        let mode = *self.term.lock().mode();
        if let Some(text) = clipboard.filter(|t| !t.is_empty()).or_else(|| self.term.lock().selection_to_string()) {
            self.paste(&text, mode);
        }
    }

    /// The link under a position on screen; with `command` held, also when the program reads the mouse.
    pub fn link_at(&self, pos: [f32; 2], command: bool) -> Option<links::Link> {
        let term = self.term.lock();
        if term.mode().intersects(TermMode::MOUSE_MODE) && !command {
            return None;
        }
        let (point, _) = self.cell_at(pos, term.grid().display_offset());
        links::link_at(&term, point)
    }

    /// A link clicked: web links open, others wait for the user's word (see `take_link_request`).
    pub fn open_link(&mut self, url: &str) {
        if links::is_safe(url) {
            links::open(url);
        } else {
            self.link_request = Some(url.to_owned());
        }
    }

    /// Typed by the user (keys, text from the input method): the view goes back to the bottom.
    pub fn type_bytes(&mut self, bytes: &[u8]) {
        self.write_user(bytes);
    }

    /// Forgets the selection (and what a program reading the mouse put aside).
    pub fn clear_selection(&mut self) {
        self.term.lock().selection = None;
        self.program_copy = None;
    }

    /// The terminal's mode (bracketed paste, application cursor keys, mouse…).
    pub fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    /// Copy (⌘ C): the selection's text, or what the program reading the mouse put aside.
    pub fn copy_text(&self) -> Option<String> {
        self.selection_text()
    }

    /// The program in front is Claude Code (Shift+Enter then goes to the line).
    pub fn runs_claude(&self) -> bool {
        self.activity.program.as_deref().is_some_and(crate::claude::is_claude)
    }

    pub(crate) fn report_mouse(&mut self, mode: TermMode, button: u8, point: Point, pressed: bool) {
        let (col, row) = (point.column.0 + 1, point.line.0.max(0) as usize + 1);
        if mode.contains(TermMode::SGR_MOUSE) {
            let suffix = if pressed { 'M' } else { 'm' };
            self.write(format!("\x1b[<{button};{col};{row}{suffix}").as_bytes());
        } else {
            let b = if pressed { button } else { 3 };
            let enc = |v: usize| (32 + v.min(223)) as u8;
            self.write(&[0x1b, b'[', b'M', 32 + b, enc(col), enc(row)]);
        }
    }
}

/// Whether saved terminal content shows anything: a character other than spaces and line breaks,
/// outside escape sequences (color codes).
pub fn has_text(bytes: &[u8]) -> bool {
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            // CSI: ESC [ parameters, then a final byte from @ to ~.
            0x1b if bytes.get(i + 1) == Some(&b'[') => {
                i += 2;
                while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                    i += 1;
                }
                i += 1;
            }
            b' ' | b'\r' | b'\n' | b'\t' | 0x1b => i += 1,
            _ => return true,
        }
    }
    false
}

/// How long a pane's size must stay before its program is told.
const RESIZE_SETTLE: Duration = Duration::from_millis(120);

/// Under this, a pane's size is not passed on to its grid and its program.
const MIN_COLS: usize = 20;
const MIN_ROWS: usize = 2;

/// See `Terminal::dump`.
fn dump_term<L: EventListener>(term: &Term<L>, max_lines: usize) -> Vec<u8> {
    use alacritty_terminal::term::cell::Flags;
    use std::fmt::Write as _;
    let grid = term.grid();
    let (history, screen, cols) = (grid.history_size() as i32, grid.screen_lines() as i32, grid.columns());
    let last = grid.cursor.point.line.0 - 1;
    let first = (-history).max(last - max_lines as i32 + 1);
    let mut out = String::new();
    let mut style = String::new();
    let sgr = |cell: &alacritty_terminal::term::cell::Cell| -> String {
        let mut codes = vec!["0".to_owned()];
        for (flag, code) in [(Flags::BOLD, "1"), (Flags::DIM, "2"), (Flags::ITALIC, "3"), (Flags::UNDERLINE, "4"), (Flags::INVERSE, "7"), (Flags::HIDDEN, "8"), (Flags::STRIKEOUT, "9")] {
            if cell.flags.contains(flag) {
                codes.push(code.to_owned());
            }
        }
        for (color, base) in [(cell.fg, 30), (cell.bg, 40)] {
            match color {
                Color::Named(n) if (n as usize) < 8 => codes.push((base + n as usize).to_string()),
                Color::Named(n) if (n as usize) < 16 => codes.push((base + 60 + n as usize - 8).to_string()),
                Color::Named(_) => {}
                Color::Indexed(i) => codes.push(format!("{};5;{i}", base + 8)),
                Color::Spec(rgb) => codes.push(format!("{};2;{};{};{}", base + 8, rgb.r, rgb.g, rgb.b)),
            }
        }
        format!("\x1b[{}m", codes.join(";"))
    };
    // Rows going on from a "restored" line left out.
    let mut skipping = false;
    for line in first..=last.min(screen - 1) {
        let row = &grid[Line(line)];
        let wrapped = row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
        // The "restored" line shown last time is not kept: it would pile up with each restart (nor what
        // a prompt redrawn over it left there).
        let text: String = (0..cols).map(|c| row[Column(c)].c).collect();
        let text = text.trim();
        if skipping || (row[Column(0)].flags.contains(Flags::DIM) && text.starts_with("── ")) {
            skipping = wrapped;
            continue;
        }
        // Trailing blanks are dropped (unless the line goes on on the next row).
        let end = if wrapped { cols } else { (0..cols).rev().find(|&c| row[Column(c)].c != ' ' || row[Column(c)].bg != Color::Named(NamedColor::Background)).map_or(0, |c| c + 1) };
        for c in 0..end {
            let cell = &row[Column(c)];
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let s = sgr(cell);
            if s != style {
                out.push_str(&s);
                style = s;
            }
            out.push(if cell.c == '\0' { ' ' } else { cell.c });
            if let Some(extra) = cell.zerowidth() {
                out.extend(extra);
            }
        }
        if !wrapped {
            if style != "\x1b[0m" {
                out.push_str("\x1b[0m");
                style = "\x1b[0m".to_owned();
            }
            let _ = write!(out, "\r\n");
        }
    }
    out.push_str("\x1b[0m");
    let out = out.into_bytes();
    // Only blank lines and color codes: nothing worth showing again.
    if has_text(&out) { out } else { Vec::new() }
}

/// What follows a usual shell prompt at the start of `line`: "user@host", then anything without
/// spaces or with a few words ("~ ", a folder...), then "# ", "$ " or "% ".
fn prompt_input(line: &str) -> Option<&str> {
    // PowerShell's usual prompt: "PS C:\\Users\\me> ".
    if let Some(rest) = line.trim_start().strip_prefix("PS ") {
        let end = rest.find("> ")?;
        return (end <= 200).then(|| &rest[end + 2..]);
    }
    let at = line.find('@')?;
    // The user name: no spaces (a prompt starts the line, possibly after "(venv) " or "[...]").
    if line[..at].trim_start().split_whitespace().last().is_none_or(|u| u.is_empty()) {
        return None;
    }
    let rest = &line[at..];
    let end = ["# ", "$ ", "% "].iter().filter_map(|p| rest.find(p)).min()?;
    // The prompt itself is short.
    if end > 120 {
        return None;
    }
    Some(&rest[end + 2..])
}

fn looks_like_password_prompt(line: &str) -> bool {
    let line = line.trim_end().to_lowercase();
    let asks = ["password", "mot de passe", "passwort", "contraseña", "passphrase"].iter().any(|w| line.contains(w));
    asks && line.ends_with(':')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_screens_are_not_kept() {
        assert!(!has_text(b"\x1b[0m"));
        assert!(!has_text(b"\x1b[0;31m  \r\n\x1b[0m"));
        assert!(has_text(b"\x1b[0mls\r\n"));
        use alacritty_terminal::event::VoidListener;
        let mut t = Term::new(TermConfig::default(), &GridSize { cols: 20, rows: 5 }, VoidListener);
        let mut parser: Processor = Processor::new();
        // Only the "restored" line and the prompt being typed: nothing to save.
        parser.advance(&mut t, "\x1b[0;2m── restauré ──\x1b[0m\r\n$ ".as_bytes());
        assert!(super::dump_term(&t, 100).is_empty());
    }

    #[test]
    fn restores_what_was_shown() {
        use alacritty_terminal::event::VoidListener;
        let size = GridSize { cols: 20, rows: 5 };
        let mut a = Term::new(TermConfig::default(), &size, VoidListener);
        let mut parser: Processor = Processor::new();
        // Colors, a line longer than the width (wrapped), then the prompt being typed.
        parser.advance(&mut a, "\x1b[31mrouge\x1b[0m normal\r\n\x1b[0;2m── restauré ──\x1b[0m\r\n0123456789abcdefghijKLMNO\r\né\r\n$ ls".as_bytes());
        let saved = super::dump_term(&a, 100);
        let text = String::from_utf8(saved.clone()).unwrap();
        assert!(!text.contains("$ ls"), "the line being typed is left out");
        // Shown again in a wider terminal: the long line is one line again.
        let mut b = Term::new(TermConfig::default(), &GridSize { cols: 40, rows: 5 }, VoidListener);
        parser.advance(&mut b, &saved);
        let row = |t: &Term<VoidListener>, l: i32| (0..t.grid().columns()).map(|c| t.grid()[Line(l)][Column(c)].c).collect::<String>().trim_end().to_owned();
        let lines: Vec<String> = (-(b.grid().history_size() as i32)..5).map(|l| row(&b, l)).filter(|l| !l.is_empty()).collect();
        assert_eq!(lines, ["rouge normal", "0123456789abcdefghijKLMNO", "é"]);
        let first = (-(b.grid().history_size() as i32)..5).find(|l| row(&b, *l) == "rouge normal").unwrap();
        assert_eq!(b.grid()[Line(first)][Column(0)].fg, Color::Named(NamedColor::Red));
        assert_eq!(b.grid()[Line(first)][Column(6)].fg, Color::Named(NamedColor::Foreground));
    }

    #[test]
    fn reads_what_follows_a_prompt() {
        assert_eq!(prompt_input("root@dev-julien:/home/pilote# ls /et"), Some("ls /et"));
        assert_eq!(prompt_input("bob@box:~$ cd Doc"), Some("cd Doc"));
        assert_eq!(prompt_input("[bob@box ~]$ vim a.t"), Some("vim a.t"));
        assert_eq!(prompt_input("(venv) bob@box:~/x$ "), Some(""));
        assert_eq!(prompt_input("total 28"), None);
        assert_eq!(prompt_input("mysql> select"), None);
        assert_eq!(prompt_input("PS C:\\Users\\Jo> cd Doc"), Some("cd Doc"), "PowerShell");
        assert_eq!(prompt_input("PS C:\\> "), Some(""));
    }

    #[test]
    fn detects_password_prompts() {
        assert!(looks_like_password_prompt("[sudo] password for fserver: "));
        assert!(looks_like_password_prompt("Password:"));
        assert!(looks_like_password_prompt("Mot de passe : "));
        assert!(looks_like_password_prompt("bob@host's password: "));
        assert!(!looks_like_password_prompt("fserver@fserver:~$ echo password"));
        assert!(!looks_like_password_prompt("Enter the new password in the file"));
    }
}
