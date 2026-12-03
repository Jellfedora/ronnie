//! Ronnie's interface under GPUI, in the « Verre » look: a wallpaper of soft colors behind panes of
//! glass. Started with `ronnie --gpui` while it replaces the egui one (see docs/migration-gpui.md).

mod colors;
mod field;
mod keys;
mod pane;
mod shell;

use std::borrow::Cow;
use std::time::Duration;

use futures_util::StreamExt;
use gpui::{App, AppContext, Application, Bounds, Global, TitlebarOptions, WindowBounds, WindowOptions, point, px, size};

use crate::config::{self, Config, Session};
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
        let config = config.unwrap_or_default();
        cx.set_global(Look::new(theme.clone(), &config));

        let saved = session.window;
        let mut bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);
        if let Some(w) = saved {
            bounds.size = size(px(w.width.max(640.0)), px(w.height.max(420.0)));
            if crate::screens::on_screen(&w) {
                bounds.origin = point(px(w.x), px(w.y));
            }
        }
        let window_bounds = match saved {
            Some(w) if w.fullscreen => WindowBounds::Fullscreen(bounds),
            Some(w) if w.maximized => WindowBounds::Maximized(bounds),
            _ => WindowBounds::Windowed(bounds),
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
            |window, cx| {
                let errors = [session_error, config_error].into_iter().flatten().collect();
                cx.new(|cx| shell::Shell::new(session, config, waker, errors, window, cx))
            },
        );
        if let Err(e) = opened {
            crate::log::info(&format!("window: {e:#}"));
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
