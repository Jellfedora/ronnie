//! The window's buttons on macOS (close, minimize, full screen), drawn by Ronnie where the system's were.
//! The system's ones, moved down to line up with the island, stuck out of the window's title band, where
//! only their top took a click; they are now put out of sight (`ui::open_window`). On Windows, where GPUI
//! hides the system's title bar, the buttons of a Windows window, in the header.

use gpui::{AnyElement, ClickEvent, Context, MouseButton, Window, WindowControlArea, div, prelude::*, px};

use super::Shell;
use super::colors::hex;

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

impl Shell {
    pub(super) fn window_lights(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        let active = window.is_window_active();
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
                div()
                    .id(("light", light as usize))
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
                    .child(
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
                            .child(crate::ui::icons::icon(glyph, 8., hex(0x000000, 0.6)).invisible().group_hover("window-lights", |s| s.visible())),
                    )
            }));
        Some(row.into_any_element())
    }
}

/// The window's buttons on Windows (minimize, maximize or restore, close): the system's title bar is hidden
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
        if !cfg!(windows) {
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
                    Caption::Maximize => window.toggle_fullscreen(),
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
