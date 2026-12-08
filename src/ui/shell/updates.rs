//! The update block under the island: a new version to install, its download, the restart.

use gpui::{AnyElement, ClickEvent, Context, FontWeight, div, prelude::*, px};

use super::Shell;
use crate::ui::Shared;
use crate::ui::colors::Glass;
use crate::update::State;

impl Shell {
    pub(super) fn update_card(&self, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.config.settings.language.strings();
        let shared = cx.global::<Shared>();
        let state = shared.updater.state();
        let progress = shared.updater.progress();
        let (title, detail) = match &state {
            State::Available(a) if shared.update_dismissed.as_deref() != Some(a.version.as_str()) => (t.update_available.replace("{v}", &a.version), None),
            State::Installing(v) => (t.installing.replace("{v}", v), None),
            State::Installed(v) if shared.update_dismissed.as_deref() != Some(v.as_str()) => (t.update_installed.replace("{v}", v), None),
            State::Failed(e) if shared.update_attempted => (t.update_failed.to_owned(), Some(e.clone())),
            _ => return None,
        };
        let button = |id: &'static str, label: &'static str, primary: bool| {
            let b = div().id(id).flex_1().h(px(30.)).rounded(px(10.)).flex().items_center().justify_center().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).cursor_pointer().child(label);
            if primary { b.bg(g.accent).text_color(g.on_accent) } else { b.bg(g.picked).hover(|s| s.bg(g.hover)) }
        };
        // A block of its own under the island, as the music's.
        let mut card = super::glass_panel(g).id("update-card").flex_none().p(px(14.)).rounded(px(22.)).border_1().border_color(g.accent).flex().flex_col().gap(px(8.)).child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(title));
        if let Some(e) = detail {
            card = card.child(div().text_size(px(11.5)).text_color(g.muted).line_clamp(3).child(e));
        }
        match state {
            State::Installing(_) => {
                let text = crate::ui::download_text(progress, t);
                if !text.is_empty() {
                    card = card.child(div().text_size(px(11.5)).text_color(g.muted).child(text));
                }
                let (done, total) = progress;
                if total > 0 {
                    let part = (done as f32 / total as f32).min(1.0);
                    card = card.child(div().h(px(3.)).rounded_full().bg(g.picked).child(div().h_full().rounded_full().bg(g.accent).w(gpui::relative(part))));
                }
            }
            State::Available(a) => {
                let later = a.version.clone();
                card = card.child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(button("upd-now", t.update_now, true).on_click(move |_, _, cx| {
                            let shared = cx.global_mut::<Shared>();
                            shared.update_attempted = true;
                            shared.updater.install(&shared.waker, a.clone());
                        }))
                        .child(button("upd-later", t.later, false).on_click(move |_, window, cx| {
                            cx.global_mut::<Shared>().update_dismissed = Some(later.clone());
                            window.refresh();
                        })),
                );
            }
            State::Installed(v) => {
                let later = v.clone();
                card = card.child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(button("upd-restart", t.restart, true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.request_close(super::Closing::Restart, window, cx))))
                        .child(button("upd-later", t.later, false).on_click(move |_, window, cx| {
                            cx.global_mut::<Shared>().update_dismissed = Some(later.clone());
                            window.refresh();
                        })),
                );
            }
            State::Failed(_) => {
                card = card.child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(button("upd-check", t.check_now, true).on_click(|_, _, cx| {
                            let shared = cx.global::<Shared>();
                            shared.updater.check(&shared.waker);
                        }))
                        .child(button("upd-close", t.close, false).on_click(|_, window, cx| {
                            cx.global_mut::<Shared>().update_attempted = false;
                            window.refresh();
                        })),
                );
            }
            _ => {}
        }
        Some(card.into_any_element())
    }
}
