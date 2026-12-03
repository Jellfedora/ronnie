//! Ronnie's interface under GPUI, in the « Verre » look: a wallpaper of soft colors behind panes of
//! glass. Started with `ronnie --gpui` while it replaces the egui one (see docs/migration-gpui.md).

mod colors;
mod field;
mod keys;
mod pane;
mod shell;
mod textarea;

use std::borrow::Cow;
use std::time::Duration;

use std::collections::BTreeMap;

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
    /// The wallpaper behind the glass (see `colors::WALLPAPERS`).
    pub wallpaper: String,
}

impl Global for Look {}

impl Look {
    pub fn new(theme: Theme, config: &Config) -> Self {
        Self {
            glass: colors::Glass::of(&theme),
            theme,
            font_size: config.settings.font_size,
            line_height: 1.2,
            plain_clipboard: config.settings.shortcuts.plain_clipboard,
            wallpaper: config.settings.wallpaper.clone(),
        }
    }
}

/// What the windows share: the configuration, the tabs and panes closed (to reopen them), each
/// window's tabs (written in the session by the first one), and the services started once.
pub struct Shared {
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
    pub waker: Waker,
    pub askpass: crate::askpass::Server,
    pub sysmon: crate::sysmon::Monitor,
}

impl Global for Shared {}

impl Shared {
    /// Writes the session and the configuration when they changed. Returns what went wrong.
    pub fn save(&mut self) -> Vec<String> {
        let mut errors = Vec::new();
        let mut windows = self.windows.values().cloned();
        let main = windows.next().unwrap_or_default();
        let session = Session { tabs: main.tabs, active: main.active, closed: self.closed.clone(), closed_panes: self.closed_panes.clone(), window: main.window, windows: windows.collect() };
        if session != self.saved_session
            && let Some(path) = config::session_path()
        {
            match config::save(&path, &session) {
                Ok(()) => self.saved_session = session,
                Err(e) => errors.push(format!("{e:#}")),
            }
        }
        if self.config != self.saved_config
            && let Some(path) = config::config_path()
        {
            match config::save_config_file(&path, &self.config) {
                Ok(()) => self.saved_config = self.config.clone(),
                Err(e) => errors.push(format!("{e:#}")),
            }
        }
        errors
    }
}

/// A pane id no other pane of any window has.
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
                traffic_light_position: Some(point(px(26.), px(26.))),
            }),
            app_id: Some(crate::update::APP_ID.to_owned()),
            window_min_size: Some(size(px(640.), px(420.))),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| shell::Shell::new(slot, tabs, active, state, errors, window, cx)),
    );
    if let Err(e) = opened {
        crate::log::info(&format!("window: {e:#}"));
    }
}

/// A `Waker` for the background work: each wake redraws the windows, at once or after the delay
/// asked. Wakes coming in a burst (a terminal streaming) make one redraw.
fn waker(cx: &mut App) -> Waker {
    let (tx, mut rx) = futures_channel::mpsc::unbounded::<Option<Duration>>();
    cx.spawn(async move |cx| {
        while let Some(after) = rx.next().await {
            match after {
                None => {
                    // Everything waiting now goes with this redraw.
                    while rx.try_recv().is_ok() {}
                    if cx.update(|cx| cx.refresh_windows()).is_err() {
                        break;
                    }
                }
                Some(after) => {
                    cx.spawn(async move |cx| {
                        cx.background_executor().timer(after).await;
                        let _ = cx.update(|cx| cx.refresh_windows());
                    })
                    .detach();
                }
            }
        }
    })
    .detach();
    Waker::new(move |after| {
        let _ = tx.unbounded_send(after);
    })
}

const FONTS: [&[u8]; 5] = [
    include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMono-BoldItalic.ttf"),
    include_bytes!("../../assets/fonts/MetalMania-Regular.ttf"),
];

/// Runs the interface until its last window closes.
pub fn run(session: Session, session_error: Option<String>, config: anyhow::Result<Config>, theme: Theme) {
    Application::new().run(move |cx: &mut App| {
        if let Err(e) = cx.text_system().add_fonts(FONTS.iter().map(|b| Cow::Borrowed(*b)).collect()) {
            crate::log::info(&format!("fonts: {e:#}"));
        }
        let waker = waker(cx);
        let config_error = config.as_ref().err().map(|e| format!("{e:#}"));
        let mut config = config.unwrap_or_default();
        migrate_shortcuts(&mut config);
        // The special themes come back later: whoever wears one goes back to the default, and the
        // choice is forgotten (the user's decision).
        let theme = if crate::theme::SPECIAL_THEMES.contains(&config.settings.theme.as_str()) {
            config.settings.theme = crate::theme::DEFAULT_THEME.to_owned();
            crate::theme::Preset::find(crate::theme::DEFAULT_THEME).theme()
        } else {
            theme
        };
        cx.set_global(Look::new(theme.clone(), &config));
        cx.set_global(Shared {
            saved_config: config.clone(),
            config,
            rev: 0,
            closed: session.closed.clone(),
            closed_panes: session.closed_panes.clone(),
            windows: BTreeMap::new(),
            saved_session: session.clone(),
            next_pane: 0,
            next_slot: 0,
            quitting: false,
            askpass: crate::askpass::Server::start(),
            sysmon: crate::sysmon::Monitor::start(&waker),
            waker,
        });
        cx.on_app_quit(|cx| {
            cx.global_mut::<Shared>().quitting = true;
            crate::askpass::cleanup();
            async {}
        })
        .detach();

        let errors = [session_error, config_error].into_iter().flatten().collect();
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
        cx.activate(true);
    });
}
