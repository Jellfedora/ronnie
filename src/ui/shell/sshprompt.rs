//! A question from an ssh without terminal (SFTP), or a new host's key (any ssh): a password typed, the
//! key trusted or not, answered in the window.

use gpui::{BoxShadow, ClickEvent, Context, Entity, FontWeight, InteractiveElement, KeyDownEvent, ParentElement, Styled, Subscription, Window, div, point, prelude::*, px};

use super::{Shell, glass_panel, with_alpha_hsla};
use crate::ui::Look;
use crate::ui::field::{Field, FieldEvent};

pub(super) struct SshPrompt {
    prompt: crate::askpass::Prompt,
    /// A new host's key: its fingerprint and kind.
    host_key: Option<(String, String)>,
    /// The answer typed (a password, or a question of the server).
    field: Option<Entity<Field>>,
    /// ssh's whole message shown (a host key).
    details: bool,
    _sub: Option<Subscription>,
}

impl Shell {
    /// Takes the next question waiting, if none is shown.
    pub(super) fn take_ssh_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ssh_prompt.is_some() {
            return;
        }
        let Some(prompt) = cx.global::<crate::ui::Shared>().ssh_prompts.try_recv().ok() else { return };
        self.show_ssh_prompt(prompt, window, cx);
    }

    pub(super) fn show_ssh_prompt(&mut self, prompt: crate::askpass::Prompt, window: &mut Window, cx: &mut Context<Self>) {
        let host_key = crate::askpass::is_host_key_prompt(&prompt.text).then(|| crate::askpass::host_key_fingerprint(&prompt.text)).flatten();
        let (field, sub) = if host_key.is_none() && prompt.secret {
            let field = cx.new(|cx| Field::new("", cx).secret());
            let sub = cx.subscribe_in(&field, window, |this, field, ev: &FieldEvent, window, cx| match ev {
                FieldEvent::Submit { .. } => {
                    let text = field.read(cx).text().to_owned();
                    this.answer_ssh_prompt(Some(text), window, cx);
                }
                FieldEvent::Cancel => this.answer_ssh_prompt(None, window, cx),
                _ => {}
            });
            window.focus(&field.read(cx).focus.clone());
            (Some(field), Some(sub))
        } else {
            window.focus(&self.focus);
            (None, None)
        };
        self.ssh_prompt = Some(SshPrompt { prompt, host_key, field, details: false, _sub: sub });
        cx.notify();
    }

    /// Sends the answer (None: cancelled) and closes the question.
    fn answer_ssh_prompt(&mut self, answer: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(asked) = self.ssh_prompt.take() {
            let _ = asked.prompt.reply.send(answer);
        }
        window.focus(&self.focus);
        cx.notify();
    }

    /// The safe answer: a host key not trusted ("no"), anything else cancelled.
    fn refuse_ssh_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let refusal = self.ssh_prompt.as_ref().is_some_and(|a| a.host_key.is_some()).then(|| "no".to_owned());
        self.answer_ssh_prompt(refusal, window, cx);
    }

    /// Keys while a question is shown: true when handled (nothing else gets them).
    pub(super) fn ssh_prompt_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(asked) = self.ssh_prompt.as_ref() else { return false };
        match ev.keystroke.key.as_str() {
            "escape" => self.refuse_ssh_prompt(window, cx),
            "enter" if asked.host_key.is_some() => self.answer_ssh_prompt(Some("yes".into()), window, cx),
            "enter" => {
                let text = asked.field.as_ref().map(|f| f.read(cx).text().to_owned());
                // A yes/no question has no field: Enter does nothing.
                if let Some(text) = text {
                    self.answer_ssh_prompt(Some(text), window, cx);
                }
            }
            // Typed into the answer.
            _ if asked.field.is_some() => return false,
            _ => {}
        }
        true
    }

    pub(super) fn ssh_prompt_box(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let asked = self.ssh_prompt.as_ref()?;
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let button = |id: &'static str, label: String, main: bool, answer: Option<String>| {
            let b = div()
                .id(id)
                .px(px(18.))
                .py(px(8.))
                .rounded_full()
                .cursor_pointer()
                .font_weight(FontWeight::SEMIBOLD)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.answer_ssh_prompt(answer.clone(), window, cx)))
                .child(label);
            if main { b.bg(g.accent).text_color(g.on_accent) } else { b.bg(g.hover).border_1().border_color(g.edge).hover(|s| s.bg(g.picked)) }
        };
        let mut panel = glass_panel(&g)
            .id("ssh-prompt")
            .w(px(if asked.host_key.is_some() { 500. } else { 470. }))
            .p(px(22.))
            .rounded(px(24.))
            .bg(with_alpha_hsla(g.panel, 0.97))
            .shadow(vec![BoxShadow { color: gpui::hsla(0., 0., 0., 0.45), offset: point(px(0.), px(24.)), blur_radius: px(60.), spread_radius: px(0.) }])
            .flex()
            .flex_col()
            .gap(px(10.))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let buttons = div().flex().justify_end().gap(px(8.)).pt(px(6.));
        match &asked.host_key {
            // A new host's key: its fingerprint, trusted or not.
            Some((fingerprint, kind)) => {
                let details = asked.details;
                panel = panel
                    .child(div().text_size(px(17.)).font_weight(FontWeight::BOLD).child(t.ssh_hostkey_title.replace("{host}", &asked.prompt.host)))
                    .child(div().text_size(px(13.5)).text_color(g.muted).child(t.ssh_hostkey_text))
                    .child(
                        div()
                            .p(px(12.))
                            .rounded(px(12.))
                            .bg(g.hover)
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .when(!kind.is_empty(), |d| d.child(div().text_size(px(11.5)).font_weight(FontWeight::BOLD).text_color(g.muted).child(kind.clone())))
                            .child(div().font_family(crate::ui::pane::mono_font()).text_size(px(13.)).text_color(g.accent).child(fingerprint.clone())),
                    )
                    .child(
                        div()
                            .id("ssh-hostkey-details")
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .cursor_pointer()
                            .text_size(px(12.))
                            .text_color(g.muted)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                if let Some(asked) = this.ssh_prompt.as_mut() {
                                    asked.details = !asked.details;
                                }
                                cx.notify();
                            }))
                            .child(if details { "▾" } else { "▸" })
                            .child(t.ssh_hostkey_details),
                    )
                    .when(details, |d| {
                        d.child(div().id("ssh-hostkey-raw").max_h(px(200.)).overflow_y_scroll().p(px(10.)).rounded(px(12.)).bg(g.hover).font_family(crate::ui::pane::mono_font()).text_size(px(11.5)).children(asked.prompt.text.lines().map(|l| div().child(l.to_owned()))))
                    })
                    .child(buttons.child(button("ssh-no", t.cancel.to_owned(), false, Some("no".into()))).child(button("ssh-yes", t.ssh_hostkey_trust.to_owned(), true, Some("yes".into()))));
            }
            None => {
                panel = panel
                    .child(div().text_size(px(17.)).font_weight(FontWeight::BOLD).child(t.ssh_prompt_title.replace("{host}", &asked.prompt.host)))
                    .child(div().p(px(10.)).rounded(px(12.)).bg(g.hover).font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).children(asked.prompt.text.lines().map(|l| div().child(l.to_owned()))));
                panel = match &asked.field {
                    Some(field) => panel
                        .child(div().h(px(34.)).px(px(10.)).rounded(px(10.)).border_1().border_color(g.edge).bg(g.hover).flex().items_center().child(field.clone()))
                        .child(buttons.child(button("ssh-cancel", t.cancel.to_owned(), false, None)).child({
                            let field = field.clone();
                            div()
                                .id("ssh-ok")
                                .px(px(18.))
                                .py(px(8.))
                                .rounded_full()
                                .cursor_pointer()
                                .font_weight(FontWeight::SEMIBOLD)
                                .bg(g.accent)
                                .text_color(g.on_accent)
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    let text = field.read(cx).text().to_owned();
                                    this.answer_ssh_prompt(Some(text), window, cx);
                                }))
                                .child(t.confirm)
                        })),
                    // A yes/no question of the server.
                    None => panel.child(
                        buttons
                            .child(button("ssh-cancel", t.cancel.to_owned(), false, None))
                            .child(button("ssh-no", "no".into(), false, Some("no".into())))
                            .child(button("ssh-yes", "yes".into(), true, Some("yes".into()))),
                    ),
                };
            }
        }
        Some(
            div()
                .id("ssh-veil")
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(gpui::hsla(0., 0., 0., 0.35))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| this.refuse_ssh_prompt(window, cx)))
                .child(panel),
        )
    }
}
