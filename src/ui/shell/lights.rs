//! The window's buttons on macOS (close, minimize, full screen), drawn by Ronnie where the system's were.
//! The system's ones, moved down to line up with the island, stuck out of the window's title band, where
//! only their top took a click; they are now put out of sight (`ui::open_window`). On Windows, where GPUI
//! hides the system's title bar, the buttons of a Windows window, in the header.

use gpui::{AnyElement, ClickEvent, Context, MouseButton, Window, WindowControlArea, div, prelude::*, px};

use super::Shell;
use super::colors::{hex, stone};

/// Where the first one's middle is, from the window's top left corner, and how far apart they are.
const FIRST: (f32, f32) = (33., 34.);
const STEP: f32 = 20.;
const SIZE: f32 = 12.;

#[derive(Clone, Copy)]
enum Light {
    Close,
    Minimize,
    FullScreen,
}

/// One of them standing out (the Obsidienne theme): a small button, thick, its top lit, going down when
/// pressed.
fn button(color: gpui::Hsla, lit: bool, group: gpui::SharedString, glyph: impl IntoElement) -> gpui::Div {
    use super::obsidian::mix;
    use gpui::{linear_color_stop, linear_gradient};
    const THICK: f32 = 3.;
    let side = mix(stone(0x0b0a0f), color, 0.5);
    let fade = |from, to| linear_gradient(180., linear_color_stop(from, 0.), linear_color_stop(to, 1.));
    let shade = |color, y: f32, blur: f32| gpui::BoxShadow { color, offset: gpui::point(px(0.), px(y)), blur_radius: px(blur), spread_radius: px(0.) };
    let mut around = vec![shade(hex(0x000000, 0.6), 2., 4.)];
    if lit {
        around.push(shade(super::with_alpha_hsla(color, 0.35), 0., 8.));
    }
    let disc = || div().absolute().left_0().size(px(SIZE)).rounded_full();
    div()
        .relative()
        .size(px(SIZE))
        // Its foot, then its side up to its face.
        .child(disc().top(px(THICK)).bg(side).shadow(around))
        .child(div().absolute().left_0().top(px(SIZE / 2.)).w(px(SIZE)).h(px(THICK)).bg(side))
        .child(
            disc()
                .id("face")
                .top_0()
                .bg(fade(mix(color, gpui::white(), 0.35), mix(color, gpui::black(), 0.12)))
                .group_active(group, |s| s.top(px(THICK - 0.5)))
                .flex()
                .items_center()
                .justify_center()
                .child(div().absolute().top(px(1.)).left(px(SIZE * 0.22)).w(px(SIZE * 0.56)).h(px(3.5)).rounded_full().bg(fade(hex(0xffffff, if lit { 0.75 } else { 0.3 }), hex(0xffffff, 0.05))))
                .child(glyph),
        )
}

impl Shell {
    /// Where the name's middle is in the Obsidienne theme: the column's, further right in a narrow one, for
    /// these buttons not to touch it.
    pub(super) fn name_middle(&self) -> f32 {
        let middle = super::GAP + self.island_w() / 2.;
        if cfg!(target_os = "macos") { middle.max(152.) } else { middle }
    }

    pub(super) fn window_lights(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        let active = window.is_window_active();
        let raised = cx.global::<crate::ui::Look>().glass.obsidian;
        let lights = [(Light::Close, 0xff5f57, "light-x"), (Light::Minimize, 0xfebc2e, "light-minus"), (Light::FullScreen, 0x28c840, "light-plus")];
        let row = div()
            .id("window-lights")
            .group("window-lights")
            .absolute()
            .left(px(FIRST.0 - SIZE / 2. - 4.))
            .top(px(FIRST.1 - SIZE / 2. - 4.))
            .flex()
            // Each one STEP wide with its padding: no gap.
            .gap(px(STEP - SIZE - 8.))
            .children(lights.into_iter().map(|(light, color, glyph)| {
                let face = if active { hex(color, 1.) } else { hex(0x8e8e93, 0.45) };
                let glyph = crate::ui::icons::icon(glyph, 8., hex(0x000000, 0.6)).invisible().group_hover("window-lights", |s| s.visible());
                let group = gpui::SharedString::from(format!("light-{}", light as usize));
                div()
                    .id(("light", light as usize))
                    .group(group.clone())
                    // A larger spot to click than what shows.
                    .p(px(4.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        match light {
                            Light::Close => {
                                if this.should_close(window, cx) {
                                    window.remove_window();
                                }
                            }
                            Light::Minimize => window.minimize_window(),
                            Light::FullScreen => window.toggle_fullscreen(),
                        }
                    }))
                    .child(if raised { button(if active { hex(color, 1.) } else { stone(0x55515f) }, active, group, glyph) } else {
                        div()
                            .size(px(SIZE))
                            .rounded_full()
                            .bg(face)
                            .border_1()
                            .border_color(hex(0x000000, 0.12))
                            .flex()
                            .items_center()
                            .justify_center()
                            // What it does, under the pointer (on all three, as the system's).
                            .child(glyph)
                    })
            }));
        Some(row.into_any_element())
    }
}

/// The window's buttons on Windows and Linux drawing its frame (minimize, maximize or restore, close): the system's title bar is hidden
/// (`ui::open_window`), so Ronnie draws them at the right of its header, round as the bell and the gear.
/// Each one is a window control area: Windows takes the clicks as on its own buttons (the layouts to snap
/// the window to under the pointer on maximize). Their `on_click` is only reached where it doesn't (full
/// screen).
#[derive(Clone, Copy)]
enum Caption {
    Minimize,
    Maximize,
    Close,
}

impl Shell {
    pub(super) fn window_buttons(&self, maximized: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.own_frame {
            return None;
        }
        let g = cx.global::<crate::ui::Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let buttons = [
            (Caption::Minimize, "win-minimize", t.window_minimize, WindowControlArea::Min),
            (Caption::Maximize, if maximized { "win-restore" } else { "win-maximize" }, if maximized { t.window_restore } else { t.window_maximize }, WindowControlArea::Max),
            (Caption::Close, "win-close", t.window_close, WindowControlArea::Close),
        ];
        let row = super::glass_panel(&g).h(px(44.)).rounded_full().flex().flex_none().items_center().gap(px(2.)).px(px(5.)).occlude().children(buttons.into_iter().map(|(caption, glyph, tip, area)| {
            let close = matches!(caption, Caption::Close);
            div()
                .id(("caption", caption as usize))
                .group("caption")
                .size(px(34.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .window_control_area(area)
                .hover(|s| if close { s.bg(super::colors::danger()) } else { s.bg(g.hover) })
                .tooltip(super::tree::tooltip(tip))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| match caption {
                    Caption::Minimize => window.minimize_window(),
                    // Windows: only reached in full screen. Linux: every click.
                    Caption::Maximize if cfg!(windows) || window.is_fullscreen() => window.toggle_fullscreen(),
                    Caption::Maximize => window.zoom_window(),
                    Caption::Close => {
                        if this.should_close(window, cx) {
                            window.remove_window();
                        }
                    }
                }))
                .child(crate::ui::icons::icon(glyph, 15., g.text).when(close, |i| i.group_hover("caption", |s| s.text_color(gpui::white()))))
        }));
        Some(row.into_any_element())
    }
}

impl Shell {
    /// Linux drawing its frame: the window's edges and corners resize it (none when maximized or full
    /// screen, nor along a side tiled against another window or the screen's edge), drawn as a thin
    /// line, glass's edge: without the system's shadow, the window would blend into what is behind.
    pub(super) fn resize_edges(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        use gpui::{CursorStyle, ResizeEdge};
        if !cfg!(target_os = "linux") || !self.own_frame || window.is_maximized() || window.is_fullscreen() {
            return None;
        }
        let tiling = match window.window_decorations() {
            gpui::Decorations::Client { tiling } => tiling,
            gpui::Decorations::Server => return None,
        };
        const EDGE: f32 = 5.;
        const CORNER: f32 = 12.;
        let grip = |edge: ResizeEdge, cursor: CursorStyle| {
            div()
                .id(("resize", edge as usize))
                .absolute()
                .occlude()
                .cursor(cursor)
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(edge);
                })
        };
        let edge = cx.global::<crate::ui::Look>().glass.edge;
        let mut layer = div().absolute().top_0().left_0().size_full().border_color(edge);
        layer = layer.when(!tiling.top, |d| d.border_t_1()).when(!tiling.bottom, |d| d.border_b_1()).when(!tiling.left, |d| d.border_l_1()).when(!tiling.right, |d| d.border_r_1());
        if !tiling.top {
            layer = layer.child(grip(ResizeEdge::Top, CursorStyle::ResizeUpDown).top_0().left(px(CORNER)).right(px(CORNER)).h(px(EDGE)));
        }
        if !tiling.bottom {
            layer = layer.child(grip(ResizeEdge::Bottom, CursorStyle::ResizeUpDown).bottom_0().left(px(CORNER)).right(px(CORNER)).h(px(EDGE)));
        }
        if !tiling.left {
            layer = layer.child(grip(ResizeEdge::Left, CursorStyle::ResizeLeftRight).left_0().top(px(CORNER)).bottom(px(CORNER)).w(px(EDGE)));
        }
        if !tiling.right {
            layer = layer.child(grip(ResizeEdge::Right, CursorStyle::ResizeLeftRight).right_0().top(px(CORNER)).bottom(px(CORNER)).w(px(EDGE)));
        }
        if !tiling.top && !tiling.left {
            layer = layer.child(grip(ResizeEdge::TopLeft, CursorStyle::ResizeUpLeftDownRight).top_0().left_0().size(px(CORNER)));
        }
        if !tiling.top && !tiling.right {
            layer = layer.child(grip(ResizeEdge::TopRight, CursorStyle::ResizeUpRightDownLeft).top_0().right_0().size(px(CORNER)));
        }
        if !tiling.bottom && !tiling.left {
            layer = layer.child(grip(ResizeEdge::BottomLeft, CursorStyle::ResizeUpRightDownLeft).bottom_0().left_0().size(px(CORNER)));
        }
        if !tiling.bottom && !tiling.right {
            layer = layer.child(grip(ResizeEdge::BottomRight, CursorStyle::ResizeUpLeftDownRight).bottom_0().right_0().size(px(CORNER)));
        }
        Some(layer.into_any_element())
    }
}

/// The window taken along by the pointer, its button down, as from a title bar. Windows: the system's
/// move asked for at once (posted, to run once Ronnie is done with the press); macOS: AppKit's; Linux: GPUI's.
pub(super) fn begin_window_move(window: &Window) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
        use windows_sys::Win32::UI::WindowsAndMessaging::{HTCAPTION, PostMessageW, SC_MOVE, WM_SYSCOMMAND};
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(h) = handle.as_raw()
        {
            // SAFETY: the live window's own handle, on the thread that owns it.
            unsafe {
                ReleaseCapture();
                PostMessageW(h.hwnd.get() as _, WM_SYSCOMMAND, (SC_MOVE | HTCAPTION) as usize, 0);
            }
        }
    }
    // GPUI leaves it undone on macOS: the window server takes the window along from the press under way.
    #[cfg(target_os = "macos")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use objc2::MainThreadMarker;
        if let (Some(mtm), Ok(handle)) = (MainThreadMarker::new(), HasWindowHandle::window_handle(window))
            && let RawWindowHandle::AppKit(appkit) = handle.as_raw()
            && let Some(event) = objc2_app_kit::NSApplication::sharedApplication(mtm).currentEvent()
        {
            // SAFETY: the handle points to the live NSView of this window, on the main thread.
            let view: &objc2_app_kit::NSView = unsafe { appkit.ns_view.cast().as_ref() };
            if let Some(w) = view.window() {
                w.performWindowDragWithEvent(&event);
            }
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    window.start_window_move();
}
