//! « Music »: the Subsonic server (Navidrome…), its user and password, and a connection test.

use std::sync::mpsc::{Receiver, TryRecvError};

use gpui::{AnyElement, ClickEvent, Context, Entity, FontWeight, Subscription, div, prelude::*, px};

use super::{Shell, card, row};
use crate::i18n::Strings;
use crate::subsonic::Failure;
use crate::ui::colors::Glass;
use crate::ui::field::{Field, FieldEvent};

pub(in crate::ui::shell) struct MusicForm {
    url: Entity<Field>,
    user: Entity<Field>,
    password: Entity<Field>,
    reveal: bool,
    password_changed: bool,
    saved: bool,
    error: Option<String>,
    testing: Option<Receiver<Result<String, Failure>>>,
    tested: Option<Result<String, Failure>>,
    _subs: Vec<Subscription>,
}

impl Shell {
    fn music_form(&mut self, cx: &mut Context<Self>) {
        if self.music_form.is_some() {
            return;
        }
        let t = self.config.settings.language.strings();
        let s = self.config.settings.subsonic.clone();
        let field = |text: String, hint: &str, cx: &mut Context<Self>| {
            let hint = hint.to_owned();
            cx.new(|cx| {
                let mut f = Field::new(hint, cx);
                f.set_text(text, cx);
                f
            })
        };
        let url = field(s.url.clone(), "https://music.example.com", cx);
        let user = field(s.user.clone(), "", cx);
        let password = cx.new(|cx| Field::new(if s.password_saved { t.password_saved } else { "" }, cx).secret());
        let typed = |password: bool| {
            move |this: &mut Self, _: Entity<Field>, ev: &FieldEvent, cx: &mut Context<Self>| {
                if let FieldEvent::Changed = ev
                    && let Some(f) = this.music_form.as_mut()
                {
                    f.saved = false;
                    f.error = None;
                    if password {
                        f.password_changed = true;
                    }
                    cx.notify();
                }
            }
        };
        let subs = vec![cx.subscribe(&url, typed(false)), cx.subscribe(&user, typed(false)), cx.subscribe(&password, typed(true))];
        self.music_form = Some(MusicForm { url, user, password, reveal: false, password_changed: false, saved: false, error: None, testing: None, tested: None, _subs: subs });
    }

    pub(super) fn music_page(&mut self, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.music_form(cx);
        let configured = !self.config.settings.subsonic.url.is_empty();
        let Some(form) = self.music_form.as_mut() else { return Vec::new() };
        if let Some(rx) = &form.testing {
            match rx.try_recv() {
                Ok(outcome) => {
                    form.tested = Some(outcome);
                    form.testing = None;
                }
                Err(TryRecvError::Disconnected) => form.testing = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let boxed = |f: &Entity<Field>| div().w(px(320.)).px(px(10.)).py(px(6.)).rounded(px(10.)).bg(g.picked).border_1().border_color(g.edge).text_size(px(13.)).child(f.clone());
        let reveal = div()
            .id("music-reveal")
            .px(px(6.))
            .cursor_pointer()
            .child(crate::ui::icons::icon(if form.reveal { "eye-off" } else { "eye" }, 16., g.muted))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(f) = this.music_form.as_mut() {
                    f.reveal = !f.reveal;
                    let secret = !f.reveal;
                    f.password.update(cx, |p, cx| p.set_secret(secret, cx));
                }
                cx.notify();
            }));
        let rows = vec![
            row(g, t.subsonic_url, Some(t.subsonic_url_desc), boxed(&form.url)),
            row(g, t.db_user, None, boxed(&form.user)),
            row(g, t.db_password, Some(t.subsonic_password_desc), div().flex().items_center().gap(px(4.)).child(reveal).child(boxed(&form.password))),
        ];
        let ready = !form.url.read(cx).text().trim().is_empty() && !form.user.read(cx).text().trim().is_empty();
        let testing = form.testing.is_some();
        let pill = |id: &'static str, label: String, on: bool| div().id(id).px(px(16.)).py(px(7.)).rounded_full().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).when(!on, |d| d.opacity(0.5)).when(on, |d| d.cursor_pointer()).child(label);
        let mut actions = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(pill("music-save", t.save.to_owned(), ready).bg(g.accent).text_color(g.on_accent).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if ready {
                    this.music_save(cx);
                }
            })))
            .child(pill("music-test", format!("⚡  {}", t.db_test), ready && !testing).bg(g.picked).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if ready && !testing {
                    this.music_test(cx);
                }
            })));
        if configured {
            actions = actions.child(pill("music-forget", t.subsonic_forget.to_owned(), true).border_1().border_color(crate::ui::colors::danger()).text_color(crate::ui::colors::danger()).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                crate::ssh::delete_password(crate::subsonic::PASSWORD_ID);
                this.config.settings.subsonic = crate::config::Subsonic::default();
                this.music_form = None;
                cx.notify();
            })));
        }
        let status: Option<AnyElement> = match (&form.testing, &form.tested) {
            (Some(_), _) => Some(div().text_size(px(12.5)).text_color(g.muted).child(t.db_testing).into_any_element()),
            (None, Some(Ok(server))) => Some(div().text_size(px(12.5)).text_color(crate::ui::colors::success()).child(format!("✓  {}", t.db_test_ok.replace("{v}", server))).into_any_element()),
            (None, Some(Err(failure))) => {
                let text = match failure {
                    Failure::Unreachable(e) => format!("{} : {e}", t.subsonic_unreachable),
                    Failure::Refused | Failure::NoToken => t.subsonic_refused.to_owned(),
                    Failure::NotSubsonic => t.subsonic_not_subsonic.to_owned(),
                    Failure::Server(e) => e.clone(),
                };
                Some(div().text_size(px(12.5)).text_color(crate::ui::colors::danger()).child(format!("✗  {text}")).into_any_element())
            }
            _ => None,
        };
        let note: Option<AnyElement> = if let Some(e) = &form.error {
            Some(div().text_size(px(12.5)).text_color(crate::ui::colors::danger()).child(e.clone()).into_any_element())
        } else if form.saved && form.testing.is_none() && form.tested.is_none() {
            Some(div().text_size(px(12.5)).text_color(g.muted).child(format!("✓  {}", t.subsonic_saved)).into_any_element())
        } else {
            None
        };
        vec![card(g, Some(t.subsonic_section), rows), actions.into_any_element(), div().flex().flex_col().gap(px(6.)).children(status).children(note).into_any_element()]
    }

    fn music_save(&mut self, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(form) = self.music_form.as_mut() else { return };
        if form.password_changed {
            let password = form.password.read(cx).text().to_owned();
            let saved = if password.is_empty() {
                crate::ssh::delete_password(crate::subsonic::PASSWORD_ID);
                Ok(false)
            } else {
                crate::ssh::save_password(crate::subsonic::PASSWORD_ID, &password).map(|()| true)
            };
            match saved {
                Ok(saved) => self.config.settings.subsonic.password_saved = saved,
                Err(e) => {
                    form.error = Some(format!("{} : {e}", t.keychain_failed));
                    cx.notify();
                    return;
                }
            }
        }
        let url = crate::subsonic::normalize_url(form.url.read(cx).text());
        let user = form.user.read(cx).text().trim().to_owned();
        form.url.update(cx, |f, cx| f.set_text(url.clone(), cx));
        form.user.update(cx, |f, cx| f.set_text(user.clone(), cx));
        let saved = self.config.settings.subsonic.password_saved;
        form.password.update(cx, |f, cx| {
            f.set_text("", cx);
            f.set_placeholder(if saved { t.password_saved } else { "" });
        });
        self.config.settings.subsonic.url = url;
        self.config.settings.subsonic.user = user;
        if let Some(form) = self.music_form.as_mut() {
            form.password_changed = false;
            form.saved = true;
        }
        // Saved: tried at once.
        self.music_test(cx);
    }

    fn music_test(&mut self, cx: &mut Context<Self>) {
        let saved = self.config.settings.subsonic.password_saved;
        let Some(form) = self.music_form.as_mut() else { return };
        if form.testing.is_some() {
            return;
        }
        let typed = form.password.read(cx).text().to_owned();
        let password = if form.password_changed || !saved { typed } else { crate::ssh::load_password(crate::subsonic::PASSWORD_ID).unwrap_or_default() };
        let (url, user) = (form.url.read(cx).text().to_owned(), form.user.read(cx).text().trim().to_owned());
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = cx.global::<crate::ui::Shared>().waker.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::subsonic::Server::new(&url, &user, &password).ping());
            waker.request_repaint();
        });
        form.tested = None;
        form.testing = Some(rx);
        cx.notify();
    }
}
