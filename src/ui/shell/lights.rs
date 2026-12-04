//! The window's buttons on macOS (close, minimize, full screen), drawn by Ronnie where the system's were.
//! The system's ones, moved down to line up with the island, stuck out of the window's title band, where
//! only their top took a click; they are now put out of sight (`ui::open_window`).

use gpui::{AnyElement, ClickEvent, Context, MouseButton, Window, div, prelude::*, px};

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
        let lights = [(Light::Close, 0xff5f57, "×"), (Light::Minimize, 0xfebc2e, "−"), (Light::FullScreen, 0x28c840, "+")];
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
                            .text_size(px(11.))
                            .line_height(px(SIZE))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(hex(0x000000, 0.55))
                            // What it does, under the pointer (on all three, as the system's).
                            .child(div().invisible().group_hover("window-lights", |s| s.visible()).child(glyph)),
                    )
            }));
        Some(row.into_any_element())
    }
}
