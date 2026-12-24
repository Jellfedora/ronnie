//! Ronnie's interface under GPUI, in the « Verre » look: a wallpaper of soft colors behind panes of
//! glass. Started with `ronnie --gpui` while it replaces the egui one (see docs/migration-gpui.md).

mod code;
pub(crate) mod colors;
mod field;
mod icons;
mod attention;
mod keys;
mod menubar;
mod noteedit;
mod pane;
mod selecttext;
mod shell;
mod textarea;
mod upside;
mod winter;
pub(crate) mod teams;

use std::borrow::Cow;
use std::time::{Duration, Instant};

use std::collections::{BTreeMap, HashMap};

use futures_util::StreamExt;
use gpui::{App, AppContext, Application, Bounds, Global, TitlebarOptions, WindowBounds, WindowOptions, point, px, size};

use crate::config::{self, Config, Layout, Session, SessionTab, SessionWindow, WindowState};
use crate::pane::PaneId;
use crate::theme::Theme;
use crate::waker::Waker;

/// What every view draws with, kept in GPUI's globals: the theme, its glass, the terminal's font.
#[derive(Clone)]
pub struct Look {
    pub theme: Theme,
    pub glass: colors::Glass,
    pub font_size: f32,
    /// A terminal row's height, as a multiple of the font size.
    pub line_height: f32,
    /// Outside macOS, plain Ctrl+C copies a selection and Ctrl+V pastes.
    pub plain_clipboard: bool,
    /// The keys that, held, make the wheel change the terminals' text size (the interface's zoom of
    /// egui's days does the same: GPUI has no zoom).
    pub text_wheels: [crate::config::ZoomWheel; 2],
    /// Programs may put text on the clipboard (OSC 52).
    pub clipboard_from_programs: bool,
    /// The wallpaper behind the glass (see `colors::WALLPAPERS`).
    pub wallpaper: String,
    /// The Christmas theme's snow, fairy lights and sleigh (see `shell::christmas`).
    pub christmas_motion: bool,
}

impl Global for Look {}

impl Look {
    pub fn new(theme: Theme, config: &Config) -> Self {
        colors::wear_stone(theme.stone);
        Self {
            glass: colors::Glass::of(&theme),
            // The Christmas theme brings its winter night.
            wallpaper: if theme.christmas { colors::CHRISTMAS_WALLPAPER.to_owned() } else if theme.obsidian { colors::obsidian_wallpaper(colors::hsla(theme.accent)) } else { config.settings.wallpaper.clone() },
            christmas_motion: theme.christmas && config.settings.christmas_motion,
            theme,
            font_size: config.settings.font_size,
            line_height: 1.2,
            plain_clipboard: config.settings.shortcuts.plain_clipboard,
            clipboard_from_programs: config.settings.clipboard_from_programs,
            text_wheels: [config.settings.shortcuts.text_wheel, config.settings.shortcuts.zoom_wheel],
        }
    }
}

/// What the windows share: the configuration, the tabs and panes closed (to reopen them), each
/// window's tabs (written in the session by the first one), and the services started once.
pub struct Shared {
    /// A tab or an item for the next window opened (see `shell::tabwindow`).
    pub moving: Option<Box<dyn std::any::Any>>,
    /// The main window opened (its startup screen, tour and questions done there only).
    pub main_opened: bool,
    /// The Claude button over Teams: its process (`ronnie teams-claude`), while the setting is on.
    pub assist: crate::assist::Assist,
    pub config: Config,
    saved_config: Config,
    /// Bumped at each change of `config` (see `Shell::share_config`).
    pub rev: u64,
    pub closed: Vec<SessionTab>,
    pub closed_panes: Vec<Layout>,
    /// Each open window's tabs, by its slot, in the order the windows were opened.
    pub windows: BTreeMap<u64, SessionWindow>,
    saved_session: Session,
    next_pane: PaneId,
    next_slot: u64,
    /// The app is quitting: the windows closing keep their tabs in the session.
    pub quitting: bool,
    /// Another Ronnie runs and writes: this one writes nothing.
    pub read_only: bool,
    /// The configuration may be written (not when it couldn't be read, or saving failed).
    config_writable: bool,
    /// The session isn't saved (it, or the configuration, couldn't be read).
    session_frozen: bool,
    /// When config.json was last written by us or read: an edit elsewhere changes it.
    config_mtime: Option<std::time::SystemTime>,
    _lock: Option<std::fs::File>,
    /// Ronnie's updates: looked for every ten minutes, installed when asked.
    pub updater: crate::update::Updater,
    /// The version whose update card was closed (« Later »): a newer one shows it again.
    pub update_dismissed: Option<String>,
    /// An install was asked: its failure is told.
    pub update_attempted: bool,
    /// The automatic backup at work.
    pub auto_backup: crate::backup::AutoBackupState,
    /// What went wrong away from any window (the automatic backup…), told by the first one.
    pub errors: Vec<String>,
    /// Claude Code's events (done, waiting) and Claude's asks (`ronnie panes`…), from its hooks.
    pub claude_events: std::sync::Arc<std::sync::Mutex<Vec<(crate::claude::Event, std::time::Instant)>>>,
    pub claude_asks: crate::claude::Asks,
    pub waker: Waker,
    pub askpass: crate::askpass::Server,
    /// Questions of ssh processes without terminal (and new host keys), asked by a window.
    pub ssh_prompts: std::sync::mpsc::Receiver<crate::askpass::Prompt>,
    /// The health of the SSH servers open in a tab of any window (each window's, by its slot), and
    /// those whose full disk was told.
    pub health: crate::health::Monitors,
    pub health_open: HashMap<u64, std::collections::HashSet<uuid::Uuid>>,
    pub disk_alerted: std::collections::HashSet<uuid::Uuid>,
    pub sysmon: crate::sysmon::Monitor,
    /// What takes the room on the disks, scanned when asked (see shell/diskpage.rs).
    pub disk: crate::diskscan::Disk,
    /// The notes, shared by the windows (see shell/notespage.rs).
    pub notes: crate::notes::Notes,
    /// The notes Claude left (see `claude::watch_notes`), until a window adds them.
    /// The week's recap (see shell/recap.rs).
    pub recap: shell::recap::Recap,
    /// The project tracking (see shell/trackdata.rs).
    pub track: shell::trackdata::TrackData,
    /// The radio and the music library (see shell/musicdata.rs).
    pub music: shell::musicdata::MusicData,
    /// Node.js, the environments, the mail catcher (see shell/devdata.rs).
    pub dev: shell::devdata::DevData,
    /// The PHP projects and the databases brought in (see shell/projdata.rs).
    pub projects: shell::projdata::ProjData,
    pub claude_notes: std::sync::Arc<std::sync::Mutex<Vec<crate::claude::NewNote>>>,
    /// The notifications' history (see shell/notifpage.rs).
    pub notif_log: shell::notifpage::NotifLog,
}

impl Global for Shared {}

impl Shared {
    /// Writes the session and the configuration when they changed. Returns what went wrong.
    pub fn save(&mut self) -> Vec<String> {
        let mut errors = Vec::new();
        if self.read_only {
            return errors;
        }
        let t = self.config.settings.language.strings();
        let mut windows = self.windows.values().cloned();
        let main = windows.next().unwrap_or_default();
        let session = Session { tabs: main.tabs, active: main.active, closed: self.closed.clone(), closed_panes: self.closed_panes.clone(), window: main.window, windows: windows.collect() };
        if session != self.saved_session
            && !self.session_frozen
            && let Some(path) = config::session_path()
        {
            match config::save(&path, &session) {
                Ok(()) => self.saved_session = session,
                Err(e) => errors.push(format!("{e:#}")),
            }
        }
        if self.config != self.saved_config
            && self.config_writable
            && let Some(path) = config::config_path()
        {
            match config::save_config_file(&path, &self.config) {
                Ok(()) => {
                    self.saved_config = self.config.clone();
                    self.config_mtime = config::modified(&path);
                }
                Err(e) => {
                    errors.push(format!("{} : {e:#}", t.config_save_failed));
                    // Not again every second: the next outside edit of the file retries.
                    self.config_writable = false;
                }
            }
        }
        errors.extend(self.notif_log.save());
        errors
    }

    /// How many tabs are open, in every window.
    pub fn open_tabs(&self) -> usize {
        self.windows.values().map(|w| w.tabs.len()).sum()
    }

    /// Starts writing today's automatic backup, if it is on (and none is being written), from the
    /// files as they are now.
    pub fn auto_backup_start(&mut self) {
        if self.read_only || self.auto_backup.job.is_some() || self.config.settings.auto_backup.folder.is_none() {
            return;
        }
        let errors = self.save();
        self.errors.extend(errors);
        self.auto_backup.job = crate::backup::start_auto(&self.config, self.open_tabs());
    }

    /// Takes in a backup written, and starts one when due (looked at every few minutes).
    pub fn auto_backup_poll(&mut self) {
        if self.auto_backup.job.as_ref().is_some_and(|j| j.is_finished()) {
            let done = self.auto_backup.job.take().map(|j| j.join().unwrap_or_else(|_| Err("panic".to_owned())));
            match done {
                Some(Ok(path)) => {
                    crate::log::info(&format!("automatic backup written to {}", path.display()));
                    self.auto_backup.last = Some((chrono::Local::now(), path));
                    self.auto_backup.error = None;
                }
                Some(Err(e)) => {
                    crate::log::error(&format!("automatic backup: {e}"));
                    // Told once, not at each try.
                    if self.auto_backup.error.is_none() {
                        self.errors.push(format!("{} : {e}", self.config.settings.language.strings().auto_backup_failed));
                    }
                    self.auto_backup.error = Some(e);
                }
                None => {}
            }
        }
        let Some(folder) = self.config.settings.auto_backup.folder.clone() else {
            self.auto_backup.seen = None;
            self.auto_backup.last = None;
            return;
        };
        if self.auto_backup.checked.is_some_and(|c| c.elapsed() < crate::backup::AUTO_EVERY) {
            return;
        }
        self.auto_backup.checked = Some(std::time::Instant::now());
        if self.auto_backup.seen.as_ref() != Some(&folder) {
            self.auto_backup.last = crate::backup::last_auto(&folder);
            self.auto_backup.seen = Some(folder.clone());
        }
        if crate::backup::auto_due(&folder, self.config.settings.auto_backup.every) {
            self.auto_backup_start();
        }
    }

    /// Ronnie closes: the backup of the configuration as it is left, waited for (if asked).
    pub fn auto_backup_on_exit(&mut self) {
        if let Some(job) = self.auto_backup.job.take() {
            let _ = job.join();
        }
        if !self.config.settings.auto_backup.on_close {
            return;
        }
        self.auto_backup_start();
        if let Some(Ok(Err(e))) = self.auto_backup.job.take().map(|j| j.join()) {
            crate::log::error(&format!("automatic backup: {e}"));
        }
    }

    /// Nothing written by this instance any more (its configuration being replaced or erased).
    pub fn freeze(&mut self) {
        self.read_only = true;
        self.config_writable = false;
    }

    /// The configuration replaced (imported, reset): a new instance started, without the lock.
    pub fn relaunch_replaced(&mut self) -> anyhow::Result<()> {
        self.freeze();
        self._lock = None;
        self.updater.relaunch()
    }

    /// The configuration written again (after an edit of it in the settings that was valid).
    pub fn allow_writing(&mut self) {
        self.config_writable = !self.read_only;
    }

    /// Lets a new instance (the update installed) take over: nothing is written after this, and the
    /// lock is freed so that it doesn't start read-only.
    pub fn hand_over(&mut self) -> anyhow::Result<()> {
        self.read_only = true;
        self._lock = None;
        let started = self.updater.relaunch();
        if started.is_err() {
            // Still running: saving again, unless another instance took the lock meanwhile.
            if let Ok(lock) = config::lock_instance() {
                self._lock = lock;
                self.read_only = false;
            }
        }
        started
    }

    /// config.json edited in another editor: read again (and given to the windows). Returns what
    /// went wrong.
    pub fn reload_if_edited(&mut self) -> Option<String> {
        let path = config::config_path()?;
        let mtime = config::modified(&path);
        if mtime.is_none() || mtime == self.config_mtime {
            return None;
        }
        self.config_mtime = mtime;
        let read = std::fs::read_to_string(&path).map_err(anyhow::Error::from).and_then(|text| Ok(Config::from_json(&text)?));
        match read {
            Ok(mut config) => {
                config.normalize();
                self.config_writable = !self.read_only;
                self.saved_config = config.clone();
                self.config = config;
                self.rev += 1;
                None
            }
            Err(e) => {
                // Kept running with the current one, without writing over the file being edited.
                self.config_writable = false;
                Some(format!("{} : {e:#}", self.config.settings.language.strings().config_not_loaded))
            }
        }
    }
}

/// A pane id no other pane of any window has.
/// The window's handles can be asked for: GPUI 0.2's X11 windows have them `unimplemented!()`
/// (Ronnie crashed at launch under X11), only its Wayland ones answer. Same choice as GPUI's
/// (`guess_compositor`): Wayland when WAYLAND_DISPLAY is set, else X11.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn window_handles() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty())
}

pub fn new_pane_id(cx: &mut App) -> PaneId {
    let shared = cx.global_mut::<Shared>();
    shared.next_pane += 1;
    shared.next_pane
}

/// ⌘ K opens the palette now: clearing the terminal moves to ⌘ ⇧ K for those who kept the old key.
fn migrate_shortcuts(config: &mut Config) {
    if config.settings.shortcuts.clear_pane == config::Shortcut::command('K') {
        config.settings.shortcuts.clear_pane = config::Shortcut(if cfg!(target_os = "macos") { "Cmd+Shift+K" } else { "Ctrl+Alt+Shift+K" }.into());
    }
}

/// Opens a window with `tabs` (a new terminal when there are none), where it was (`state`) or in the
/// middle of the screen.
pub fn open_window(tabs: Vec<SessionTab>, active: usize, state: Option<WindowState>, errors: Vec<String>, cx: &mut App) {
    let mut bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);
    if let Some(w) = state {
        bounds.size = size(px(w.width.max(640.0)), px(w.height.max(420.0)));
        if crate::screens::on_screen(&w) {
            bounds.origin = point(px(w.x), px(w.y));
        }
    }
    let window_bounds = match state {
        Some(w) if w.fullscreen => WindowBounds::Fullscreen(bounds),
        Some(w) if w.maximized => WindowBounds::Maximized(bounds),
        _ => WindowBounds::Windowed(bounds),
    };
    let slot = {
        let shared = cx.global_mut::<Shared>();
        shared.next_slot += 1;
        shared.next_slot
    };
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(window_bounds),
            titlebar: Some(TitlebarOptions {
                title: Some(if config::OFFICIAL { "Ronnie" } else { "Ronnie (dev)" }.into()),
                appears_transparent: true,
                // The system's buttons out of sight: Ronnie draws its own there (`shell/lights.rs`), since
                // where they line up with the island they stuck out of the title band and took few clicks.
                traffic_light_position: Some(if cfg!(target_os = "macos") { point(px(-200.), px(0.)) } else { point(px(26.), px(26.)) }),
            }),
            app_id: Some(crate::update::APP_ID.to_owned()),
            // Linux: no title bar of the system's, Ronnie draws the window's buttons as on Windows (the
            // system may refuse: its own bar then, and Ronnie's buttons hidden).
            window_decorations: if cfg!(target_os = "linux") { Some(gpui::WindowDecorations::Client) } else { None },
            window_min_size: Some(size(px(640.), px(420.))),
            // A test instance (a debug hook) opens behind, so as not to take the keys typed elsewhere.
            focus: std::env::var_os("RONNIE_GPUI_EDITOR").is_none(),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| shell::Shell::new(slot, tabs, active, state, errors, window, cx)),
    );
    if let Err(e) = opened {
        crate::log::info(&format!("window: {e:#}"));
    }
}

/// The redraws asked for later: one timer at most for each delay. What shows the time going by (the
/// song, the recap's count…) asks again at every redraw, whatever caused it: a timer for each would
/// have every redraw bring another one, for ever, up to the screen's rate.
#[derive(Default)]
struct Later(HashMap<Duration, Instant>);

impl Later {
    /// Whether a timer must be started; one already waits for this delay otherwise.
    fn ask(&mut self, after: Duration, now: Instant) -> bool {
        self.0.insert(after, now + after).is_none()
    }

    /// The timer of this delay rang: how long it has still to wait for what was asked since it
    /// started (None: nothing, it ends).
    fn fired(&mut self, after: Duration, now: Instant) -> Option<Duration> {
        let left = self.0.get(&after)?.saturating_duration_since(now);
        if left.is_zero() {
            self.0.remove(&after);
            return None;
        }
        Some(left)
    }
}

/// A `Waker` for the background work: each wake redraws the windows, at once or after the delay
/// asked. Wakes coming in a burst (a terminal streaming) make one redraw, and those redraws come at
/// most every `BURST_FRAME`: the whole window is drawn again each time, and a program rewriting its
/// screen (Claude Code at work) would otherwise have it drawn at the screen's rate. A wake after a
/// quiet moment (a key's echo) is drawn at once.
fn waker(cx: &mut App) -> Waker {
    const BURST_FRAME: Duration = Duration::from_millis(33);
    let (tx, mut rx) = futures_channel::mpsc::unbounded::<Option<Duration>>();
    cx.spawn(async move |cx| {
        let pending = std::rc::Rc::new(std::cell::RefCell::new(Later::default()));
        let later = |cx: &mut gpui::AsyncApp, after: Duration| {
            if !pending.borrow_mut().ask(after, Instant::now()) {
                return;
            }
            let pending = pending.clone();
            cx.spawn(async move |cx| {
                let mut wait = after;
                loop {
                    cx.background_executor().timer(wait).await;
                    let again = pending.borrow_mut().fired(after, Instant::now());
                    if cx.update(|cx| cx.refresh_windows()).is_err() {
                        break;
                    }
                    match again {
                        Some(left) => wait = left,
                        None => break,
                    }
                }
            })
            .detach();
        };
        let mut last: Option<Instant> = None;
        while let Some(after) = rx.next().await {
            match after {
                None => {
                    if let Some(wait) = last.map(|at| BURST_FRAME.saturating_sub(at.elapsed())).filter(|w| !w.is_zero()) {
                        cx.background_executor().timer(wait).await;
                    }
                    // Everything waiting now goes with this redraw; a redraw asked for later stays so.
                    while let Ok(next) = rx.try_recv() {
                        if let Some(after) = next {
                            later(cx, after);
                        }
                    }
                    last = Some(Instant::now());
                    if cx.update(|cx| cx.refresh_windows()).is_err() {
                        break;
                    }
                }
                Some(after) => later(cx, after),
            }
        }
    })
    .detach();
    Waker::new(move |after| {
        let _ = tx.unbounded_send(after);
    })
}

/// The Obsidienne theme's titles.
pub(crate) const WIDE_FONT: &[u8] = include_bytes!("../../assets/fonts/ArchivoWide-Regular.ttf");

/// The logo's letters.
pub(crate) const LOGO_FONT: &[u8] = include_bytes!("../../assets/fonts/MetalMania-Regular.ttf");

pub(crate) const FONTS: [&[u8]; 57] = [
    include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMono-BoldItalic.ttf"),
    LOGO_FONT,
    WIDE_FONT,
    include_bytes!("../../assets/fonts/FiraCode-Regular.ttf"),
    include_bytes!("../../assets/fonts/FiraCode-Bold.ttf"),
    include_bytes!("../../assets/fonts/CascadiaCode-Regular.ttf"),
    include_bytes!("../../assets/fonts/CascadiaCode-Bold.ttf"),
    include_bytes!("../../assets/fonts/CascadiaCode-Italic.ttf"),
    include_bytes!("../../assets/fonts/CascadiaCode-BoldItalic.ttf"),
    include_bytes!("../../assets/fonts/IBMPlexMono-Regular.ttf"),
    include_bytes!("../../assets/fonts/IBMPlexMono-Bold.ttf"),
    include_bytes!("../../assets/fonts/IBMPlexMono-Italic.ttf"),
    include_bytes!("../../assets/fonts/IBMPlexMono-BoldItalic.ttf"),
    include_bytes!("../../assets/fonts/Hack-Regular.ttf"),
    include_bytes!("../../assets/fonts/Hack-Bold.ttf"),
    include_bytes!("../../assets/fonts/Hack-Italic.ttf"),
    include_bytes!("../../assets/fonts/Hack-BoldItalic.ttf"),
    include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/Inter-Bold.ttf"),
    include_bytes!("../../assets/fonts/Inter-ExtraBold.ttf"),
    include_bytes!("../../assets/fonts/AtkinsonHyperlegible-Regular.ttf"),
    include_bytes!("../../assets/fonts/AtkinsonHyperlegible-Bold.ttf"),
    include_bytes!("../../assets/fonts/Bitter-Bold.ttf"),
    include_bytes!("../../assets/fonts/Bitter-Regular.ttf"),
    include_bytes!("../../assets/fonts/Bitter-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/ChakraPetch-Bold.ttf"),
    include_bytes!("../../assets/fonts/ChakraPetch-Regular.ttf"),
    include_bytes!("../../assets/fonts/ChakraPetch-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/ComicNeue-Bold.ttf"),
    include_bytes!("../../assets/fonts/ComicNeue-Regular.ttf"),
    include_bytes!("../../assets/fonts/CourierPrime-Bold.ttf"),
    include_bytes!("../../assets/fonts/CourierPrime-BoldItalic.ttf"),
    include_bytes!("../../assets/fonts/CourierPrime-Italic.ttf"),
    include_bytes!("../../assets/fonts/CourierPrime-Regular.ttf"),
    include_bytes!("../../assets/fonts/Fredoka-Bold.ttf"),
    include_bytes!("../../assets/fonts/Fredoka-Regular.ttf"),
    include_bytes!("../../assets/fonts/Fredoka-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/Nunito-Bold.ttf"),
    include_bytes!("../../assets/fonts/Nunito-Regular.ttf"),
    include_bytes!("../../assets/fonts/Nunito-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/SpaceGrotesk-Bold.ttf"),
    include_bytes!("../../assets/fonts/SpaceGrotesk-Regular.ttf"),
    include_bytes!("../../assets/fonts/SpaceGrotesk-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/SpaceMono-Bold.ttf"),
    include_bytes!("../../assets/fonts/SpaceMono-BoldItalic.ttf"),
    include_bytes!("../../assets/fonts/SpaceMono-Italic.ttf"),
    include_bytes!("../../assets/fonts/SpaceMono-Regular.ttf"),
    include_bytes!("../../assets/fonts/VT323-Regular.ttf"),
    include_bytes!("../../assets/fonts/VictorMono-Bold.ttf"),
    include_bytes!("../../assets/fonts/VictorMono-BoldItalic.ttf"),
    include_bytes!("../../assets/fonts/VictorMono-Italic.ttf"),
    include_bytes!("../../assets/fonts/VictorMono-Regular.ttf"),
];

/// The interface's fonts to pick from: the system's, then those Ronnie brings.
pub const UI_FONTS: [&str; 9] = [SYSTEM_FONT, "Inter", "Atkinson Hyperlegible", "Space Grotesk", "Nunito", "Fredoka", "Chakra Petch", "Bitter", "Comic Neue"];
const SYSTEM_FONT: &str = ".SystemUIFont";
/// The terminals' and the code's fonts (Ronnie brings them all: the same everywhere).
pub const MONO_FONTS: [&str; 9] = ["JetBrains Mono", "Fira Code", "Cascadia Code", "IBM Plex Mono", "Hack", "Space Mono", "Victor Mono", "Courier Prime", "VT323"];

static UI_FONT: std::sync::RwLock<&str> = std::sync::RwLock::new(SYSTEM_FONT);
static MONO_FONT: std::sync::RwLock<&str> = std::sync::RwLock::new(MONO_FONTS[0]);

/// The interface's font, as picked.
pub fn ui_font() -> &'static str {
    *UI_FONT.read().unwrap()
}

/// The terminals' and the code's font, as picked.
pub fn mono_font() -> &'static str {
    *MONO_FONT.read().unwrap()
}

/// The fonts of the settings put on (one unknown: the default).
pub fn set_fonts(settings: &crate::config::Settings) {
    let ui = UI_FONTS.iter().find(|f| **f == settings.ui_font).copied().unwrap_or(SYSTEM_FONT);
    let mono = MONO_FONTS.iter().find(|f| **f == settings.mono_font).copied().unwrap_or(MONO_FONTS[0]);
    *UI_FONT.write().unwrap() = ui;
    *MONO_FONT.write().unwrap() = mono;
}

/// Runs the interface until its last window closes.
pub fn run(session: Session, session_error: Option<String>, config: anyhow::Result<Config>, theme: Theme) {
    Application::new().with_assets(icons::Assets).run(move |cx: &mut App| {
        #[cfg(target_os = "macos")]
        attention::set_dock_icon();
        if let Err(e) = cx.text_system().add_fonts(FONTS.iter().map(|b| Cow::Borrowed(*b)).collect()) {
            crate::log::info(&format!("fonts: {e:#}"));
        }
        let waker = waker(cx);
        let mut errors = Vec::new();
        // One Ronnie writes the configuration: a second one only reads it.
        let (lock, read_only) = match config::lock_instance() {
            Ok(lock) => {
                // What a crash left running for the projects, stopped.
                crate::projects::clean_up();
                (lock, false)
            }
            Err(()) => (None, true),
        };
        let lang = config.as_ref().map(|c| c.settings.language).unwrap_or_default();
        let t = lang.strings();
        if read_only {
            errors.push(t.already_running.to_owned());
        }
        // A configuration that couldn't be read: not written over, and the session (whose tabs lost
        // their links to the profiles) not saved, until a restart with a valid file.
        let mut config_writable = !read_only;
        let mut session_frozen = false;
        let mut config = match config {
            Ok(mut c) => {
                // Passwords saved in the system keychain by earlier versions aren't read any more.
                if let Some(saved) = crate::ssh::saved_password_ids() {
                    for host in c.ssh.iter_mut().filter(|h| h.password_saved && !saved.contains(&h.id)) {
                        host.password_saved = false;
                    }
                }
                c
            }
            Err(e) => {
                config_writable = false;
                session_frozen = true;
                errors.push(format!("{} : {e:#}", t.config_not_loaded));
                Config::default()
            }
        };
        if let Some(e) = session_error {
            session_frozen = true;
            errors.push(format!("{} : {e}", t.session_not_loaded));
        }
        // A config migrated from older files is written out as config.json on the first save.
        let saved_config = if config::config_path().is_some_and(|p| p.exists()) { config.clone() } else { Config::default() };
        crate::terminal::set_default_scrollback(config.settings.scrollback.clamp(*config::SCROLLBACK_LINES.start(), *config::SCROLLBACK_LINES.end()));
        #[cfg(target_os = "macos")]
        menubar::start(cx, config.settings.language.strings());
        if !read_only && let Some(dir) = config::config_dir() {
            // What older versions kept for what went (the usage statistics, the notes' sync…).
            for gone in ["telemetry.json", "notes-sync.json", ".rewards-sealed"] {
                let _ = std::fs::remove_file(dir.join(gone));
            }
        }
        migrate_shortcuts(&mut config);
        // Christmas: the theme put on by itself once each season, the one worn before given back after
        // it. Out of season, whoever still wears it gets theirs back.
        let season = crate::theme::christmas_year(chrono::Local::now().date_naive());
        let mut theme = theme;
        let s = &mut config.settings;
        if config_writable && let Some(year) = season && s.christmas_worn != year {
            s.christmas_worn = year;
            if s.theme != crate::theme::CHRISTMAS_THEME {
                s.theme_before_christmas = Some(std::mem::replace(&mut s.theme, crate::theme::CHRISTMAS_THEME.to_owned()));
                theme = crate::theme::Preset::find(crate::theme::CHRISTMAS_THEME).theme();
                shell::christmas::WELCOME.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        } else if season.is_none() && s.theme == crate::theme::CHRISTMAS_THEME {
            s.theme = s.theme_before_christmas.take().unwrap_or_else(|| crate::theme::DEFAULT_THEME.to_owned());
            theme = crate::theme::Preset::find(&s.theme).theme();
        }
        // The other special themes come back later: whoever wears one goes back to the default, and the
        // choice is forgotten (the user's decision).
        if crate::theme::SPECIAL_THEMES.contains(&config.settings.theme.as_str()) && config.settings.theme != crate::theme::CHRISTMAS_THEME {
            config.settings.theme = crate::theme::DEFAULT_THEME.to_owned();
            theme = crate::theme::Preset::find(crate::theme::DEFAULT_THEME).theme();
        }
        // The histories (and saved screens) no tab, profile or closed pane uses any more.
        if !read_only && !session_frozen {
            let mut keep = Vec::new();
            for tab in session.tabs.iter().chain(session.windows.iter().flat_map(|w| &w.tabs)).chain(&session.closed) {
                tab.tab.layout.histories(&mut keep);
            }
            for p in &config.profiles {
                p.tab.layout.histories(&mut keep);
            }
            for p in &session.closed_panes {
                p.histories(&mut keep);
            }
            crate::shell::forget_others(&keep.into_iter().collect());
        }
        // Claude's usage and hooks on, for an installed Ronnie (a dev build's path mustn't stay there).
        if config::OFFICIAL && !read_only {
            let s = &config.settings;
            if s.claude_statusline && let Err(e) = crate::claude::ensure_connected() {
                crate::log::error(&format!("claude: {e}"));
            }
            if (s.claude_notify || s.claude_context || s.claude_worklog) && let Err(e) = crate::claude::ensure_hooks(s.claude_notify, s.claude_context, s.claude_worklog) {
                crate::log::error(&format!("claude: {e}"));
            }
        }
        let known = |c: &&SessionTab| c.profile.is_some_and(|id| config.profiles.iter().any(|p| p.id == id));
        let closed = session.closed.iter().filter(known).cloned().collect();
        set_fonts(&config.settings);
        cx.set_global(Look::new(theme.clone(), &config));
        let askpass = crate::askpass::Server::start();
        let (prompts, ssh_prompts) = std::sync::mpsc::channel();
        askpass.set_prompter(prompts, &waker);
        cx.set_global(Shared {
            saved_config,
            config,
            rev: 0,
            closed,
            closed_panes: session.closed_panes.clone(),
            windows: BTreeMap::new(),
            saved_session: session.clone(),
            next_pane: 0,
            next_slot: 0,
            quitting: false,
            read_only,
            config_writable,
            session_frozen,
            config_mtime: config::config_path().and_then(|p| config::modified(&p)),
            _lock: lock,
            updater: crate::update::Updater::new(),
            update_dismissed: None,
            update_attempted: false,
            auto_backup: Default::default(),
            errors: Vec::new(),
            claude_events: Default::default(),
            claude_asks: Default::default(),
            askpass,
            ssh_prompts,
            health: Default::default(),
            health_open: Default::default(),
            disk_alerted: Default::default(),
            sysmon: crate::sysmon::Monitor::start(&waker),
            disk: Default::default(),
            notes: crate::notes::Notes::load(),
            notif_log: shell::notifpage::NotifLog::load(),
            claude_notes: Default::default(),
            recap: Default::default(),
            track: Default::default(),
            music: Default::default(),
            dev: Default::default(),
            projects: Default::default(),
            assist: Default::default(),
            moving: None,
            main_opened: false,
            waker,
        });
        {
            let shared = cx.global::<Shared>();
            crate::claude::watch_notes(shared.waker.clone(), shared.claude_notes.clone());
        }
        cx.on_app_quit(|cx| {
            cx.global_mut::<Shared>().quitting = true;
            cx.global_mut::<Shared>().notes.flush();
            // The projects' servers stopped.
            cx.global_mut::<Shared>().projects.stop_all();
            crate::askpass::cleanup();
            // The Claude button over Teams: its process ended.
            let lang = cx.global::<Shared>().config.settings.language;
            cx.global_mut::<Shared>().assist.tick(false, lang, "");
            // The automatic backup on closing: every window's tabs and screens written first.
            if cx.global::<Shared>().config.settings.auto_backup.on_close {
                for handle in cx.windows().into_iter().filter_map(|w| w.downcast::<shell::Shell>()) {
                    let _ = handle.update(cx, |shell, _, cx| shell.save_for_exit(cx));
                }
                cx.global_mut::<Shared>().auto_backup_on_exit();
            }
            async {}
        })
        .detach();
        // The automatic backup: its end looked at every few seconds, whether one is due every ten minutes.
        cx.spawn(async move |cx| {
            loop {
                if cx.update(|cx| cx.global_mut::<Shared>().auto_backup_poll()).is_err() {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(5)).await;
            }
        })
        .detach();

        {
            let shared = cx.global::<Shared>();
            crate::claude::watch_events(shared.waker.clone(), shared.claude_events.clone(), shared.claude_asks.clone());
        }
        open_window(session.tabs, session.active, session.window, errors, cx);
        for w in session.windows {
            open_window(w.tabs, w.active, w.window, Vec::new(), cx);
        }
        if cx.windows().is_empty() {
            cx.quit();
            return;
        }
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        // Updates looked for every ten minutes, by a published build only: a local one would
        // replace itself with the release.
        if config::OFFICIAL || std::env::var_os("RONNIE_UPDATE_CHECK").is_some() {
            cx.spawn(async move |cx| {
                loop {
                    let ok = cx.update(|cx| {
                        let shared = cx.global::<Shared>();
                        if shared.config.settings.auto_update {
                            shared.updater.check(&shared.waker);
                        }
                    });
                    if ok.is_err() {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_secs(10 * 60)).await;
                }
            })
            .detach();
        }
        if std::env::var_os("RONNIE_GPUI_EDITOR").is_none() {
            cx.activate(true);
        }
    });
}

/// "12,4 %  ·  3,1 / 25,0 Mo": how much of an update has arrived.
pub fn download_text((done, total): (u64, u64), t: &crate::i18n::Strings) -> String {
    let mb = |n: u64| {
        let s = format!("{:.1}", n as f64 / 1_048_576.0);
        if t.decimal_comma { s.replace('.', ",") } else { s }
    };
    match (done, total) {
        (0, _) => String::new(),
        (_, 0) => format!("{} {}", mb(done), t.unit_mb),
        _ => format!("{} %  ·  {} / {} {}", done * 100 / total, mb(done), mb(total), t.unit_mb),
    }
}

#[cfg(test)]
mod later_tests {
    use super::*;

    /// A redraw at every frame of a second and a half (a terminal streaming), each asking for another
    /// one 500 ms later: a timer alone, ringing about twice a second, and the last ask is honored.
    #[test]
    fn redraws_asked_at_every_frame_share_one_timer() {
        let after = Duration::from_millis(500);
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut later = Later::default();
        let (mut timer, mut rang) = (None, 0);
        for ms in (0..1500).step_by(33) {
            if timer.is_some_and(|t| ms >= t) {
                rang += 1;
                timer = later.fired(after, at(ms)).map(|left| ms + left.as_millis() as u64);
            }
            if later.ask(after, at(ms)) {
                assert!(timer.is_none(), "a second timer");
                timer = Some(ms + 500);
            }
        }
        assert!((2..=4).contains(&rang), "{rang}");
        // Nothing asks any more: it rings once past the last ask, then ends.
        assert_eq!(later.fired(after, at(1485)), Some(after));
        assert_eq!(later.fired(after, at(1985)), None);
        assert!(later.ask(after, at(2000)));
    }

    #[test]
    fn each_delay_has_its_own_timer() {
        let mut later = Later::default();
        let now = Instant::now();
        assert!(later.ask(Duration::from_millis(50), now));
        assert!(later.ask(Duration::from_secs(2), now));
        assert!(!later.ask(Duration::from_millis(50), now));
    }
}

#[cfg(test)]
mod font_tests {
    /// Every font proposed is brought with Ronnie: its family's name is in one of the files (the
    /// names' table keeps it in UTF-16, big endian).
    #[test]
    fn the_fonts_proposed_are_brought() {
        for family in super::UI_FONTS.iter().skip(1).chain(&super::MONO_FONTS) {
            let name: Vec<u8> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
            assert!(super::FONTS.iter().any(|f| f.windows(name.len()).any(|w| w == name)), "{family}");
        }
    }
}
