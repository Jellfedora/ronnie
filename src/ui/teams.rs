//! `ronnie teams-claude`: the Claude button beside Microsoft Teams's message box, and its panel (see
//! `crate::assist`, which reads and drives Teams). A window of its own, above the others, put by the
//! system's own calls (GPUI places a window only when opening it): over Teams's formatting button, or
//! above the message box for the panel; off the screens while there's nothing to show.

use std::borrow::Cow;
use std::io::BufRead;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{App, Application, Bounds, Context, Entity, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div, point, px, size};

use super::field::{Field, FieldEvent};
use super::textarea::TextArea;
use super::{FONTS, Look, icons};
use crate::assist::Told;
use crate::assist::common::{Field as TeamsField, Front, debug};
use crate::assist::geom::{Pos2, Rect, Vec2};
use crate::assist::os;
use crate::i18n::Strings;

/// The button's side, as the panes' Claude button.
const BUTTON: f32 = 28.0;
const PANEL: Vec2 = Vec2::new(420.0, 300.0);
/// Claude's orange.
const CLAUDE: u32 = 0xD97757;
/// Where the window waits, off the screens.
const AWAY: Pos2 = Pos2::new(-10_000.0, -10_000.0);

pub fn run() {
    os::prepare();
    let mut first = String::new();
    if std::io::stdin().read_line(&mut first).unwrap_or(0) == 0 {
        return;
    }
    let Ok(told) = serde_json::from_str::<Told>(first.trim()) else { return };
    let told = Arc::new(Mutex::new(told));
    let front = Arc::new(Mutex::new(Front::Other));
    // What Ronnie says next; its end (Ronnie gone) ends this process.
    {
        let told = told.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if let Ok(new) = serde_json::from_str::<Told>(line.trim())
                    && let Ok(mut t) = told.lock()
                {
                    *t = new;
                }
            }
            std::process::exit(0);
        });
    }
    // The app in front and Teams's box, looked at about 8 times a second.
    {
        let front = front.clone();
        std::thread::spawn(move || {
            let Some(mut watcher) = os::Watcher::new() else {
                debug("the accessibility can't be reached");
                return;
            };
            loop {
                let now = watcher.look();
                let changed = front.lock().map(|mut f| std::mem::replace(&mut *f, now.clone()) != now).unwrap_or(false);
                if changed {
                    debug(&format!("{} ({})", now.describe(), watcher.who()));
                }
                std::thread::sleep(Duration::from_millis(120));
            }
        });
    }
    Application::new().with_assets(icons::Assets).run(move |cx: &mut App| {
        #[cfg(target_os = "macos")]
        os::prepare_app();
        let _ = cx.text_system().add_fonts(FONTS.iter().map(|b| Cow::Borrowed(*b)).collect());
        let shown = told.lock().map(|t| t.clone()).ok();
        let theme = crate::theme::Preset::find(shown.as_ref().map_or(crate::theme::DEFAULT_THEME, |t| &t.theme)).theme();
        cx.set_global(Look::new(theme, &crate::config::Config::default()));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds { origin: point(px(AWAY.x), px(AWAY.y)), size: size(px(1.), px(1.)) })),
            titlebar: None,
            focus: false,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            app_id: Some("ronnie-teams-claude".into()),
            ..Default::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            #[cfg(target_os = "macos")]
            if let Some(view) = native(window) {
                os::tune_window(view);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = window;
            cx.new(|cx| {
                // Looked at again ten times a second (the watching thread, Ronnie's lines, Claude's answer).
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_millis(100)).await;
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            break;
                        }
                    }
                })
                .detach();
                Overlay { front, told, shown: None, t: crate::i18n::Lang::default().strings(), panel: None, placed: None, last: None }
            })
        });
        if let Err(e) = opened {
            crate::log::error(&format!("teams claude: {e:#}"));
            cx.quit();
        }
    });
}

/// The window's handle for the system's calls: its NSView (macOS), HWND (Windows), X11 id (Linux).
#[cfg(target_os = "macos")]
fn native(window: &Window) -> Option<std::ptr::NonNull<std::ffi::c_void>> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::AppKit(h) => Some(h.ns_view),
        _ => None,
    }
}

#[cfg(windows)]
fn native(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn native(window: &Window) -> Option<u32> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if !crate::ui::window_handles() {
        return None;
    }
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => Some(h.window as u32),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}

enum Job {
    Asking(Arc<Mutex<Option<Option<String>>>>),
    Answer(Entity<TextArea>),
    Failed,
}

struct Panel {
    app: os::App,
    field: os::El,
    anchor: Rect,
    draft: String,
    job: Job,
    /// What the user asks Claude besides (shorter, in English…), typed under the answer.
    instruction: Entity<Field>,
    /// Ronnie's process seen in front since the panel opened (the press on the button): Teams in
    /// front again after that closes it.
    seen_ours: bool,
    opened: Instant,
}

struct Overlay {
    front: Arc<Mutex<Front<os::App, os::El>>>,
    told: Arc<Mutex<Told>>,
    shown: Option<Told>,
    t: &'static Strings,
    panel: Option<Panel>,
    /// Where the window was put last, and whether it lets the mouse through.
    placed: Option<(Rect, bool)>,
    /// Teams's message box last seen, and its app.
    last: Option<(os::App, TeamsField<os::El>)>,
}

impl Overlay {
    /// The window there, that size, letting the mouse through or not (done only when it changes).
    ///
    /// Done in a task of its own, after the render: the window resized during it, GPUI (busy) would miss
    /// the new size and keep drawing at the old one (the button unseen, the panel cut to its corner).
    fn place(&mut self, window: &mut Window, rect: Rect, through: bool, cx: &mut Context<Self>) {
        if self.placed == Some((rect, through)) {
            return;
        }
        if let Some(handle) = native(window) {
            cx.spawn(async move |_, _| os::place_window(handle, rect, through)).detach();
        }
        self.placed = Some((rect, through));
    }

    fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.place(window, Rect::from_min_size(AWAY, Vec2::splat(1.0)), true, cx);
    }

    fn close(&mut self) {
        if let Some(panel) = self.panel.take() {
            debug("panel closed (asked)");
            os::back_to(&panel.app);
        }
    }

    /// Claude asked to rephrase the draft; or, `redo`, to rework its version (as the user changed it) as
    /// the user's instruction says.
    fn ask(&mut self, redo: Option<(String, String)>) {
        let Some(panel) = self.panel.as_mut() else { return };
        if panel.draft.trim().is_empty() {
            return;
        }
        let slot = Arc::new(Mutex::new(None));
        // `os::App` is a process number on macOS, a window on Linux.
        #[allow(clippy::clone_on_copy)]
        let (out, draft, app) = (slot.clone(), panel.draft.clone(), panel.app.clone());
        std::thread::spawn(move || {
            let messages = os::conversation(&app);
            debug(&format!("{} messages of the conversation read", messages.len()));
            let prompt = crate::assist::prompt(&draft, &messages, redo.as_ref().map(|(v, i)| (v.as_str(), i.as_str())));
            let answer = crate::recap::ask_claude(&prompt).map(|a| a.trim().to_owned()).filter(|a| !a.is_empty());
            if let Ok(mut out) = out.lock() {
                debug(&format!("Claude answered: {}", answer.as_ref().map_or("nothing".to_owned(), |a| format!("{} characters", a.chars().count()))));
                *out = Some(answer);
            }
        });
        debug("asking Claude");
        panel.job = Job::Asking(slot);
    }

    fn redo(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.panel.as_mut() else { return };
        let Job::Answer(area) = &panel.job else { return };
        let instruction = panel.instruction.read(cx).text().trim().to_owned();
        if instruction.is_empty() {
            return;
        }
        let version = area.read(cx).text().to_owned();
        panel.instruction.update(cx, |f, cx| f.set_text("", cx));
        self.ask(Some((version, instruction)));
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(Panel { job: Job::Answer(area), .. }) = &self.panel {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(area.read(cx).text().to_owned()));
        }
        self.close();
    }

    fn replace(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.panel.take()
            && let Job::Answer(area) = &panel.job
        {
            let answer = area.read(cx).text().to_owned();
            debug("replacing the draft in Teams");
            std::thread::spawn(move || os::paste_into(panel.app, panel.field, answer));
        }
    }

    /// The button: Claude's mark, as on the panes' bar (a rounded square behind it when hovered),
    /// opened as soon as pressed (the press brings our process in front, and Teams could take it back
    /// before the release).
    fn button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let g = cx.global::<Look>().glass.clone();
        div()
            .id("claude")
            .size(px(BUTTON))
            .rounded(px(5.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(g.hover))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| this.open(window, cx)))
            .child(super::shell::claudelist::claude_mark(15.))
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((app, field)) = self.last.clone() else { return };
        let draft = os::draft(&field.el);
        debug(&format!("panel opened, draft of {} characters", draft.chars().count()));
        let hint = self.t.teams_claude_instruction_hint;
        let instruction = cx.new(|cx| Field::new(hint, cx));
        cx.subscribe_in(&instruction, window, |this, _, e: &FieldEvent, _, cx| match e {
            FieldEvent::Submit { .. } => this.redo(cx),
            FieldEvent::Cancel => this.close(),
            _ => {}
        })
        .detach();
        // Waiting, the job replaced at once by the question to Claude (nothing asked of an empty draft).
        let waiting = Job::Asking(Arc::new(Mutex::new(None)));
        self.panel = Some(Panel { app, field: field.el, anchor: field.rect, draft, job: waiting, instruction, seen_ours: false, opened: Instant::now() });
        self.ask(None);
        cx.notify();
    }

    fn panel_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.t;
        let g = cx.global::<Look>().glass.clone();
        let Some(panel) = self.panel.as_mut() else { return div().into_any_element() };
        if let Job::Asking(slot) = &panel.job
            && let Some(answer) = slot.lock().ok().and_then(|mut s| s.take())
        {
            panel.job = match answer {
                Some(answer) => {
                    let area = cx.new(|cx| {
                        let mut area = TextArea::new("", cx);
                        area.set_text(answer, cx);
                        area
                    });
                    Job::Answer(area)
                }
                None => Job::Failed,
            };
        }
        let note = |text: &'static str| div().text_size(px(13.5)).text_color(g.muted).child(text);
        let pill = |id: &'static str, text: &'static str, strong: bool| {
            div()
                .id(id)
                .flex_none()
                .px(px(12.))
                .h(px(30.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(px(13.5))
                .bg(if strong { g.accent } else { g.picked })
                .text_color(if strong { g.on_accent } else { g.text })
                .hover(|s| s.opacity(0.85))
                .child(text)
        };
        let body = match &panel.job {
            _ if panel.draft.trim().is_empty() => note(t.teams_claude_empty).into_any_element(),
            Job::Asking(_) => note(t.teams_claude_thinking).into_any_element(),
            Job::Failed => note(t.teams_claude_failed).into_any_element(),
            Job::Answer(area) => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .flex_1()
                .min_h_0()
                .child(div().flex_1().min_h_0().rounded(px(8.)).border_1().border_color(g.edge).bg(g.pane).p(px(8.)).child(area.clone()))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(pill("replace", t.teams_claude_replace, true).on_click(cx.listener(|this, _, _, cx| this.replace(cx))))
                        .child(pill("copy", t.teams_claude_copy, false).on_click(cx.listener(|this, _, _, cx| this.copy(cx)))),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .items_center()
                        .child(pill("redo", t.teams_claude_redo, false).on_click(cx.listener(|this, _, _, cx| this.redo(cx))))
                        .child(div().flex_1().min_w_0().overflow_hidden().h(px(30.)).px(px(8.)).flex().items_center().rounded(px(8.)).border_1().border_color(g.edge).bg(g.pane).child(panel.instruction.clone())),
                )
                .into_any_element(),
        };
        let _ = window;
        div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(12.))
            .rounded(px(12.))
            .bg(g.base)
            .border_1()
            .border_color(g.accent.opacity(0.6))
            .text_color(g.text)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    this.close();
                    cx.notify();
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_1().text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(gpui::rgb(CLAUDE)).child("Claude"))
                    .child(div().id("close").cursor_pointer().px(px(6.)).text_size(px(16.)).text_color(g.muted).hover(|s| s.text_color(g.text)).child("×").on_click(cx.listener(|this, _, _, cx| {
                        this.close();
                        cx.notify();
                    }))),
            )
            .child(body)
            .into_any_element()
    }
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let told = self.told.lock().map(|t| t.clone()).ok();
        if told.is_some() && told != self.shown {
            let told = told.unwrap_or_else(|| unreachable!());
            self.t = told.lang.strings();
            let theme = crate::theme::Preset::find(&told.theme).theme();
            cx.set_global(Look::new(theme, &crate::config::Config::default()));
            self.shown = Some(told);
        }
        let mut front = self.front.lock().map(|f| f.clone()).unwrap_or_default();
        // Our window active (asked here, on the main thread): ours in front, whatever was looked at.
        if os::active() || window.is_window_active() {
            front = Front::Ours;
        }
        // The panel: closed when another app comes in front, or Teams again (once Ronnie was).
        if let Some(panel) = self.panel.as_mut() {
            let close = match &front {
                Front::Ours => {
                    panel.seen_ours = true;
                    false
                }
                Front::Other | Front::Teams { .. } => panel.seen_ours || panel.opened.elapsed() > Duration::from_secs(2),
            };
            if close {
                debug(&format!("panel closed ({})", front.describe()));
                self.panel = None;
            }
        }
        if let Some(panel) = &self.panel {
            let a = panel.anchor;
            // Above the box, kept on its screen (its menu bar left free).
            let screen = os::screen_of(a.center()).unwrap_or(Rect::EVERYTHING);
            let x = (a.max.x - PANEL.x).max(screen.min.x + 8.0).min(screen.max.x - PANEL.x - 8.0);
            let y = (a.min.y - PANEL.y - 8.0).max(screen.min.y + 30.0);
            self.place(window, Rect::from_min_size(Pos2::new(x, y), PANEL), false, cx);
            return self.panel_view(window, cx).into_any_element();
        }
        // The box last seen, kept while ours is in front (the button just pressed).
        match front {
            Front::Teams { app, field: Some(field) } => self.last = Some((app, field)),
            Front::Ours => {}
            _ => self.last = None,
        }
        let Some((_, field)) = self.last.clone() else {
            self.hide(window, cx);
            return div().into_any_element();
        };
        // Just left of Teams's formatting button; else right after the box.
        let at = match field.tool {
            Some(tool) => Pos2::new(tool.min.x - BUTTON - 4.0, tool.center().y - BUTTON / 2.0),
            None => Pos2::new(field.rect.max.x + 6.0, field.rect.center().y - BUTTON / 2.0),
        };
        self.place(window, Rect::from_min_size(at, Vec2::splat(BUTTON)), false, cx);
        div().size_full().child(self.button(cx)).into_any_element()
    }
}
