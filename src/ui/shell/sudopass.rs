//! A server's saved password typed for it: when an SSH pane whose server logs in with a saved password
//! asks for a password (sudo, su, a second ssh…), a button at the cursor types it (⌘ ↩, Ctrl ↩
//! elsewhere), followed by Enter. Never typed on its own: the prompt is only guessed from the screen.

use gpui::{
    AnyElement, BoxShadow, ClickEvent, Context, FontWeight, KeyDownEvent, Window, div, point,
    prelude::*, px,
};
use uuid::Uuid;

use super::{Shell, with_alpha_hsla};
use crate::ui::Look;

impl Shell {
    /// The server whose saved password the focused pane asks for, if it does.
    fn password_prompt(&self, cx: &gpui::App) -> Option<Uuid> {
        if self.page.is_some() || self.settings_page.is_some() {
            return None;
        }
        let tab = self.tabs.get(self.active)?;
        let host = tab.ssh.filter(|id| {
            self.config
                .ssh
                .iter()
                .any(|h| h.id == *id && h.uses_saved_password())
        })?;
        let pane = tab.panes.get(&tab.focused)?;
        pane.read(cx).term.awaits_password().then_some(host)
    }

    /// ⌘ ↩ (Ctrl ↩) at such a prompt: the password typed.
    pub(super) fn password_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let command = if cfg!(target_os = "macos") {
            m.platform && !m.control
        } else {
            m.control && !m.platform
        };
        if k.key != "enter" || !command || m.shift || m.alt {
            return false;
        }
        let Some(host) = self.password_prompt(cx) else {
            return false;
        };
        self.fill_password(host, window, cx);
        true
    }

    fn fill_password(&mut self, host: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        match crate::ssh::load_password(host) {
            Some(password) => {
                if let Some(p) = self
                    .tabs
                    .get(self.active)
                    .and_then(|t| t.panes.get(&t.focused))
                {
                    p.update(cx, |p, cx| {
                        p.term.type_text(&format!("{password}\r"));
                        cx.notify();
                    });
                }
                self.focus_pane(window, cx);
            }
            None => self.errors.push(t.fill_password_missing.to_owned()),
        }
        cx.notify();
    }

    /// The button, just after the prompt.
    pub(super) fn password_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let host = self.password_prompt(cx)?;
        let tab = self.tabs.get(self.active)?;
        let (at, cell) = tab.panes.get(&tab.focused)?.read(cx).cursor_bounds();
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let keys = if cfg!(target_os = "macos") {
            "⌘ ↩"
        } else {
            "Ctrl ↩"
        };
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(
                    div()
                        .id("fill-password")
                        .occlude()
                        .absolute()
                        .left(at.x + px(cell[0] + 8.))
                        .top(at.y - px(4.))
                        .h(px(cell[1] + 8.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(8.))
                        .bg(g.accent)
                        .text_color(g.on_accent)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .shadow(vec![BoxShadow {
                            color: gpui::hsla(0., 0., 0., 0.3),
                            offset: point(px(0.), px(4.)),
                            blur_radius: px(14.),
                            spread_radius: px(0.),
                        }])
                        .hover(|s| s.opacity(0.9))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.fill_password(host, window, cx)
                        }))
                        .child(crate::ui::icons::icon("lock", 12., g.on_accent))
                        .child(t.fill_password)
                        .child(
                            div()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded(px(5.))
                                .bg(with_alpha_hsla(g.on_accent, 0.2))
                                .text_size(px(11.))
                                .child(keys),
                        ),
                )
                .into_any_element(),
        )
    }
}
