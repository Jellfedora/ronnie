//! The Dev page's mail catcher: its server (started, stopped, its port), the mails caught (searched, a
//! page at a time, picked several at once to delete or mark) and the one read as a mail app shows it
//! (its HTML drawn on white paper, its text, HTML, headers and source, its attachments). As egui's
//! (app/mail.rs, app/mailhtml.rs, whose reading of the mail and of its HTML are used as they are).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use gpui::{AnyElement, ClickEvent, Context, Entity, FontStyle, FontWeight, HighlightStyle, Hsla, InteractiveText, RenderImage, SharedString, StrikethroughStyle, StyledText, Subscription, UnderlineStyle, Window, div, img, prelude::*, px, rgb};

use super::devpage::{DevTool, dev_mut, mail_blue, node_green};
use super::trackpage::{line, text};
use super::{Shell, with_alpha_hsla};
use crate::mailread::{self as mail, Opened};
use crate::mailhtml::{self, Block, Run, Style, TextAlign};
use crate::mailbox::Summary;
use crate::ui::colors::Glass;
use crate::ui::field::{Field, FieldEvent};
use crate::ui::icons::icon;

/// Mails a page.
const PAGE: usize = 50;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ViewTab {
    #[default]
    Preview,
    Text,
    Html,
    Headers,
    Source,
}

type Fetch = Arc<Mutex<Option<Option<Vec<u8>>>>>;

enum Img {
    Ready(Arc<RenderImage>, (f32, f32)),
    Loading(Fetch),
    Failed,
}

/// What a click asks.
#[derive(Clone)]
pub(super) enum MailAct {
    Toggle,
    Copy(String),
    SelectPage,
    SelectAll,
    Pick(String),
    Read(bool),
    Delete,
    PageBy(isize),
    ClearSearch,
    Open(String),
    Tab(ViewTab),
    Close,
    DeleteOpen,
    UnreadOpen,
    Browser,
    Reveal,
    Save(usize),
}

/// The mail catcher's state in this window.
pub(super) struct MailUi {
    search: Entity<Field>,
    port: Entity<Field>,
    _subs: [Subscription; 2],
    page: usize,
    selected: HashSet<String>,
    opened: Option<Opened>,
    tab: ViewTab,
    images: HashMap<String, Img>,
}

/// An image's bytes ready to draw, and its size.
fn picture_of(bytes: &[u8]) -> Option<Img> {
    let image = image::load_from_memory(bytes).ok()?;
    let size = (image.width() as f32, image.height() as f32);
    let image = if image.width().max(image.height()) > 2400 { image.thumbnail(2400, 2400) } else { image };
    let mut rgba = image.to_rgba8();
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some(Img::Ready(Arc::new(RenderImage::new([image::Frame::new(rgba)])), size))
}

/// The paper's colors: mails are written for a white page.
const PAPER: u32 = 0xffffff;
const INK: u32 = 0x222222;

fn hsla_of(c: ecolor::Color32) -> Hsla {
    crate::ui::colors::hsla(c)
}

fn luminance(c: ecolor::Color32) -> f32 {
    (0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32) / 255.0
}

/// A mail's link in the browser: web and mail addresses only.
fn open_link(link: &str) {
    let lower = link.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
        crate::terminal::open_url(link);
    }
}

impl Shell {
    fn ensure_mail_ui(&mut self, cx: &mut Context<Self>) {
        self.ensure_dev_ui(cx);
        if self.dev_ui.as_ref().is_some_and(|u| u.mail.is_some()) {
            return;
        }
        let t = self.config.settings.language.strings();
        let search = cx.new(|cx| Field::new(t.mail_search_hint, cx));
        let port = cx.new(|cx| Field::new("", cx));
        port.update(cx, |f, cx| f.set_text(self.config.settings.mail_port.to_string(), cx));
        let s1 = cx.subscribe(&search, |this: &mut Self, _, ev: &FieldEvent, cx| {
            if let Some(m) = this.mail_ui_mut() {
                m.page = 0;
            }
            let _ = ev;
            cx.notify();
        });
        let s2 = cx.subscribe(&port, |this: &mut Self, field, ev: &FieldEvent, cx| {
            // The port: applied with Enter, or when the field is left.
            let typed: String = field.read(cx).text().chars().filter(char::is_ascii_digit).collect();
            match ev {
                FieldEvent::Submit { .. } | FieldEvent::Tab | FieldEvent::Cancel => {
                    match typed.parse::<u16>().ok().filter(|p| *p > 0) {
                        Some(port) if port != this.config.settings.mail_port => this.mail_set_port(port, cx),
                        _ => {
                            let port = this.config.settings.mail_port.to_string();
                            field.update(cx, |f, cx| f.set_text(port, cx));
                        }
                    }
                }
                _ => {}
            }
            cx.notify();
        });
        if let Some(ui) = self.dev_ui.as_mut() {
            ui.mail = Some(MailUi { search, port, _subs: [s1, s2], page: 0, selected: HashSet::new(), opened: None, tab: ViewTab::Preview, images: HashMap::new() });
        }
    }

    fn mail_ui(&self) -> Option<&MailUi> {
        self.dev_ui.as_ref().and_then(|u| u.mail.as_ref())
    }

    fn mail_ui_mut(&mut self) -> Option<&mut MailUi> {
        self.dev_ui.as_mut().and_then(|u| u.mail.as_mut())
    }

    /// The mail page, from a notice: with that mail open (none: the list).
    pub(super) fn open_mail(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dev(Some(DevTool::Mail), window, cx);
        if !id.is_empty() {
            self.mail_open(id, cx);
        }
    }

    /// The mail with `id` shown (and marked read).
    fn mail_open(&mut self, id: &str, cx: &mut Context<Self>) {
        self.ensure_mail_ui(cx);
        let summary = {
            let store = &dev_mut(cx).0.mail_store;
            let mut store = store.lock().unwrap();
            store.set_read(&HashSet::from([id.to_owned()]), true);
            store.mails.iter().find(|m| m.id == id).cloned()
        };
        if let Some(m) = self.mail_ui_mut() {
            m.images.clear();
            m.opened = summary.and_then(|s| mail::read(&s));
            m.tab = ViewTab::Preview;
        }
    }

    /// The mails caught told of (a burst once), in a notice and by the system when Ronnie is away.
    pub(super) fn mail_poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let arrived = std::mem::take(&mut dev_mut(cx).0.mail_store.lock().unwrap().arrived);
        if arrived.is_empty() {
            return;
        }
        let t = self.config.settings.language.strings();
        let (title, body, id) = match arrived.as_slice() {
            [one] => {
                let subject = if one.subject.is_empty() { t.mail_no_subject } else { one.subject.as_str() };
                (t.mail_new.to_owned(), format!("{subject}\n{}", one.from), one.id.clone())
            }
            many => (t.mail_new_many.replace("{n}", &many.len().to_string()), many.iter().take(3).map(|m| m.subject.as_str()).collect::<Vec<_>>().join("\n"), String::new()),
        };
        let style = self.config.settings.notify_style;
        let system = !window.is_window_active() || style.system();
        crate::log::info(&format!("Mail caught ({}): told {}", arrived.len(), match (system, style.in_app()) {
            (true, true) => "by the system and in the window",
            (true, false) => "by the system",
            (false, _) => "in the window",
        }));
        if system {
            crate::notify::send(&title, &body);
        }
        if style.in_app() {
            self.lead_notice(title, body, super::notices::Lead::Mail(id));
        }
        cx.notify();
    }

    /// Another port: the server moves to it if it runs (it stays where it was if it can't).
    fn mail_set_port(&mut self, port: u16, cx: &mut Context<Self>) {
        let (d, waker) = dev_mut(cx);
        if d.mail_running().is_some() {
            let old = d.mail_server.take();
            if !d.mail_start(port, &waker) {
                d.mail_server = old;
                let port = self.config.settings.mail_port.to_string();
                if let Some(m) = self.mail_ui() {
                    m.port.clone().update(cx, |f, cx| f.set_text(port, cx));
                }
                return;
            }
        }
        self.config.settings.mail_port = port;
    }

    /// The mails the search finds, the newest first.
    fn mail_found(&self, cx: &gpui::App) -> Vec<Summary> {
        let Some(m) = self.mail_ui() else { return Vec::new() };
        let words: Vec<String> = m.search.read(cx).text().split_whitespace().map(str::to_lowercase).collect();
        cx.global::<super::Shared>().dev.mail_store.lock().unwrap().mails.iter().filter(|m| m.matches(&words)).cloned().collect()
    }

    fn mail_delete(&mut self, ids: &HashSet<String>, cx: &mut Context<Self>) {
        dev_mut(cx).0.mail_store.lock().unwrap().delete(ids);
        if let Some(m) = self.mail_ui_mut() {
            m.selected.retain(|id| !ids.contains(id));
            if m.opened.as_ref().is_some_and(|o| ids.contains(&o.id)) {
                m.opened = None;
                m.images.clear();
            }
        }
    }

    pub(super) fn mail_act(&mut self, act: MailAct, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.mail_found(cx);
        let page = self.mail_ui().map_or(0, |m| m.page);
        let shown: Vec<String> = found.iter().skip(page * PAGE).take(PAGE).map(|m| m.id.clone()).collect();
        match act {
            MailAct::Toggle => {
                let (running, port) = (dev_mut(cx).0.mail_running(), self.config.settings.mail_port);
                let (d, waker) = dev_mut(cx);
                if running.is_some() {
                    d.mail_server = None;
                    self.config.settings.mail_running = false;
                } else {
                    self.config.settings.mail_running = d.mail_start(port, &waker);
                }
            }
            MailAct::Copy(s) => cx.write_to_clipboard(gpui::ClipboardItem::new_string(s)),
            MailAct::SelectPage => {
                if let Some(m) = self.mail_ui_mut() {
                    let all = !shown.is_empty() && shown.iter().all(|id| m.selected.contains(id));
                    for id in shown {
                        if all {
                            m.selected.remove(&id);
                        } else {
                            m.selected.insert(id);
                        }
                    }
                }
            }
            MailAct::SelectAll => {
                if let Some(m) = self.mail_ui_mut() {
                    m.selected = found.iter().map(|m| m.id.clone()).collect();
                }
            }
            MailAct::Pick(id) => {
                if let Some(m) = self.mail_ui_mut()
                    && !m.selected.remove(&id)
                {
                    m.selected.insert(id);
                }
            }
            MailAct::Read(read) => {
                let ids = self.mail_ui().map(|m| m.selected.clone()).unwrap_or_default();
                dev_mut(cx).0.mail_store.lock().unwrap().set_read(&ids, read);
            }
            MailAct::Delete => {
                let ids = self.mail_ui().map(|m| m.selected.clone()).unwrap_or_default();
                self.mail_delete(&ids, cx);
            }
            MailAct::PageBy(d) => {
                if let Some(m) = self.mail_ui_mut() {
                    m.page = m.page.saturating_add_signed(d);
                }
            }
            MailAct::ClearSearch => {
                if let Some(m) = self.mail_ui_mut() {
                    m.page = 0;
                    m.search.clone().update(cx, |f, cx| f.set_text("", cx));
                }
            }
            MailAct::Open(id) => self.mail_open(&id, cx),
            MailAct::Tab(tab) => {
                if let Some(m) = self.mail_ui_mut() {
                    m.tab = tab;
                }
            }
            MailAct::Close => {
                if let Some(m) = self.mail_ui_mut() {
                    m.opened = None;
                    m.images.clear();
                }
            }
            MailAct::DeleteOpen => {
                if let Some(id) = self.mail_ui().and_then(|m| m.opened.as_ref()).map(|o| o.id.clone()) {
                    self.mail_delete(&HashSet::from([id]), cx);
                }
            }
            MailAct::UnreadOpen => {
                if let Some(id) = self.mail_ui().and_then(|m| m.opened.as_ref()).map(|o| o.id.clone()) {
                    dev_mut(cx).0.mail_store.lock().unwrap().set_read(&HashSet::from([id]), false);
                    if let Some(m) = self.mail_ui_mut() {
                        m.opened = None;
                        m.images.clear();
                    }
                }
            }
            MailAct::Browser => {
                if let Some(o) = self.mail_ui().and_then(|m| m.opened.as_ref()) {
                    mail::open_in_browser(o);
                }
            }
            MailAct::Reveal => {
                if let Some(path) = self.mail_ui().and_then(|m| m.opened.as_ref()).and_then(|o| crate::mailbox::path(&o.id)) {
                    crate::config::reveal(&path);
                }
            }
            MailAct::Save(k) => {
                let Some(a) = self.mail_ui().and_then(|m| m.opened.as_ref()).and_then(|o| o.attachments.get(k)) else { return };
                let (name, bytes) = (a.name.clone(), a.bytes.clone());
                let dir = directories::UserDirs::new().and_then(|d| d.download_dir().map(std::path::Path::to_path_buf)).unwrap_or_default();
                let chosen = cx.prompt_for_new_path(&dir, Some(&name));
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(out))) = chosen.await
                        && let Err(e) = std::fs::write(&out, &bytes)
                    {
                        let _ = this.update(cx, |this, cx| {
                            this.errors.push(format!("{} : {e}", out.display()));
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
        }
        let _ = window;
        cx.notify();
    }

    fn mail_on(&self, act: MailAct, cx: &Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.mail_act(act.clone(), window, cx);
        })
    }

    /// Development: `mail:<n>` (the n-th mail open), `tab:<text|html|headers|source>`.
    pub(super) fn mail_step(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_mail_ui(cx);
        match step.split_once(':') {
            Some(("mail", n)) => {
                let found = self.mail_found(cx);
                if let Some(m) = n.parse::<usize>().ok().and_then(|n| found.get(n)) {
                    self.mail_open(&m.id.clone(), cx);
                }
            }
            Some(("tab", tab)) => {
                let tab = match tab {
                    "text" => ViewTab::Text,
                    "html" => ViewTab::Html,
                    "headers" => ViewTab::Headers,
                    "source" => ViewTab::Source,
                    _ => ViewTab::Preview,
                };
                self.mail_act(MailAct::Tab(tab), window, cx);
            }
            _ => {}
        }
    }

    /// The mail catcher's page: its server, then the mails and the one read.
    pub(super) fn mail_view(&mut self, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_mail_ui(cx);
        let wide = window.viewport_size().width > px(1100.);
        let server = self.mail_server_line(g, cx);
        let toolbar = self.mail_toolbar(g, cx);
        let opened = self.mail_ui().is_some_and(|m| m.opened.is_some());
        let body = if wide {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .gap(px(14.))
                .child(div().w(px(400.)).flex_none().flex().flex_col().child(self.mail_list(g, cx)))
                .child(div().w(px(1.)).h_full().bg(g.edge))
                .child(div().flex_1().min_w_0().flex().flex_col().child(self.mail_read(g, false, cx)))
        } else if opened {
            div().flex_1().min_h_0().flex().flex_col().child(self.mail_read(g, true, cx))
        } else {
            div().flex_1().min_h_0().flex().flex_col().child(self.mail_list(g, cx))
        };
        div()
            .size_full()
            .p(px(24.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(20.))
                    .rounded(px(14.))
                    .bg(with_alpha_hsla(g.hover, (g.hover.a * 0.6).max(0.03)))
                    .border_1()
                    .border_color(g.edge)
                    .child(server)
                    .child(toolbar)
                    .child(body),
            )
            .into_any_element()
    }

    /// The server's line: running or not, start / stop, its port, how projects reach it.
    fn mail_server_line(&self, g: &Glass, cx: &Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let d = &cx.global::<super::Shared>().dev;
        let running = d.mail_running();
        let error = d.mail_error.clone();
        let Some(m) = self.mail_ui() else { return div().into_any_element() };
        let port = running.unwrap_or(self.config.settings.mail_port);
        let dsn = format!("smtp://127.0.0.1:{port}");
        let toggle = div()
            .id("mail-toggle")
            .h(px(28.))
            .min_w(px(90.))
            .px(px(12.))
            .rounded(px(6.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_size(px(12.5))
            .when(running.is_some(), |d| d.bg(g.hover).border_1().border_color(g.edge).text_color(g.text))
            .when(running.is_none(), |d| d.bg(node_green()).text_color(gpui::white()).font_weight(FontWeight::SEMIBOLD))
            .hover(|s| s.opacity(0.85))
            .child(if running.is_some() { t.mail_stop } else { t.mail_start })
            .on_click(self.mail_on(MailAct::Toggle, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon("mail", 18., mail_blue()))
                    .child(text(19., g.text, t.mail_title))
                    .child(match running {
                        Some(port) => div().flex().items_center().gap(px(6.)).child(div().size(px(8.)).rounded_full().bg(node_green())).child(text(12.5, g.text, t.mail_running.replace("{p}", &port.to_string()))),
                        None => div().flex().items_center().gap(px(6.)).child(div().size(px(8.)).rounded_full().border_1().border_color(g.muted)).child(text(12.5, g.muted, t.mail_stopped)),
                    })
                    .child(div().flex_1())
                    .child(text(12.5, g.muted, t.mail_port))
                    .child(div().w(px(64.)).child(super::dbpage::field_box(g, m.port.clone())))
                    .child(toggle),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(text(12.5, g.muted, t.mail_hint.replace("{p}", &port.to_string())))
                    .child(div().id("mail-dsn").px(px(8.)).py(px(2.)).rounded(px(5.)).bg(g.hover).border_1().border_color(g.edge).cursor_pointer().hover(|s| s.bg(g.picked)).font_family(crate::ui::pane::mono_font()).text_size(px(12.)).text_color(g.text).tooltip(super::tree::tooltip(t.mail_copy)).child(dsn.clone()).on_click(self.mail_on(MailAct::Copy(dsn), cx))),
            )
            .when_some(error, |d, e| d.child(text(12.5, crate::ui::colors::danger(), t.mail_not_started.replace("{e}", &e))))
            .into_any_element()
    }

    /// Search, the selection and what's done to it, the pages.
    fn mail_toolbar(&mut self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let found = self.mail_found(cx);
        let pages = found.len().div_ceil(PAGE).max(1);
        let Some(m) = self.mail_ui_mut() else { return div().into_any_element() };
        m.page = m.page.min(pages - 1);
        let page = m.page;
        let shown: Vec<&Summary> = found.iter().skip(page * PAGE).take(PAGE).collect();
        // The selection keeps to the mails still there.
        let kept: HashSet<&str> = found.iter().map(|m| m.id.as_str()).collect();
        m.selected.retain(|id| kept.contains(id.as_str()));
        let all = !shown.is_empty() && shown.iter().all(|x| m.selected.contains(&x.id));
        let some = !all && shown.iter().any(|x| m.selected.contains(&x.id));
        let n = m.selected.len();
        let searching = !m.search.read(cx).text().is_empty();
        let search = m.search.clone();
        let m = self.mail_ui().unwrap();
        let _ = m;
        let danger = crate::ui::colors::danger();
        let mut row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().id("mail-select-page").cursor_pointer().tooltip(super::tree::tooltip(t.mail_select_page)).child(super::dbpage::checkbox(g, all, some)).on_click(self.mail_on(MailAct::SelectPage, cx)))
            .child(div().w(px(260.)).child(super::dbpage::field_box(g, search)))
            .when(searching, |d| d.child(super::dbpage::icon_button(g, "mail-clear", "x", t.close).on_click(self.mail_on(MailAct::ClearSearch, cx))));
        if n > 0 {
            row = row
                .child(text(12., g.accent, if n == 1 { t.mail_selected_one.to_owned() } else { t.mail_selected.replace("{n}", &n.to_string()) }))
                .child(super::trackpage::quiet(g, "mail-read", t.mail_mark_read).h(px(24.)).on_click(self.mail_on(MailAct::Read(true), cx)))
                .child(super::trackpage::quiet(g, "mail-unread", t.mail_mark_unread).h(px(24.)).on_click(self.mail_on(MailAct::Read(false), cx)))
                .child(super::trackpage::quiet(g, "mail-delete", t.delete).h(px(24.)).text_color(danger).on_click(self.mail_on(MailAct::Delete, cx)))
                .when(all && found.len() > shown.len() && n < found.len(), |d| d.child(super::trackpage::link("mail-all", &t.mail_select_all.replace("{n}", &found.len().to_string()), g.accent).on_click(self.mail_on(MailAct::SelectAll, cx))));
        }
        let arrow = |id: &'static str, glyph: &'static str, on: bool, by: isize| {
            div().id(id).size(px(24.)).rounded(px(5.)).flex().items_center().justify_center().when(on, |d| d.cursor_pointer().hover(|s| s.bg(g.hover)).on_click(self.mail_on(MailAct::PageBy(by), cx))).child(icon(glyph, 13., if on { g.text } else { with_alpha_hsla(g.muted, 0.4) }))
        };
        row = row.child(div().flex_1());
        if !found.is_empty() {
            let from = page * PAGE + 1;
            row = row.child(text(12., g.muted, t.mail_range.replace("{a}", &from.to_string()).replace("{b}", &(from + shown.len() - 1).to_string()).replace("{n}", &found.len().to_string())));
        }
        row.child(arrow("mail-prev", "chevron-left", page > 0, -1)).child(arrow("mail-next", "chevron-right", page + 1 < pages, 1)).into_any_element()
    }

    /// The page of mails: a click reads one, its box picks it.
    fn mail_list(&self, g: &Glass, cx: &Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let found = self.mail_found(cx);
        let Some(m) = self.mail_ui() else { return div().into_any_element() };
        if found.is_empty() {
            let running = cx.global::<super::Shared>().dev.mail_running().is_some();
            let msg = if !m.search.read(cx).text().trim().is_empty() {
                t.mail_no_match
            } else if running {
                t.mail_empty
            } else {
                t.mail_empty_stopped
            };
            return div().pt(px(30.)).flex().justify_center().child(text(13., g.muted, msg)).into_any_element();
        }
        let rows: Vec<AnyElement> = found
            .iter()
            .skip(m.page * PAGE)
            .take(PAGE)
            .map(|mail| {
                let active = m.opened.as_ref().is_some_and(|o| o.id == mail.id);
                let picked = m.selected.contains(&mail.id);
                let subject = if mail.subject.is_empty() { t.mail_no_subject.to_owned() } else { mail.subject.clone() };
                div()
                    .id(SharedString::from(format!("mail-{}", mail.id)))
                    .h(px(58.))
                    .flex_none()
                    .flex()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(with_alpha_hsla(g.accent, 0.16)))
                    .when(!active && picked, |d| d.bg(with_alpha_hsla(g.accent, 0.08)))
                    .when(!active && !picked, |d| d.hover(|s| s.bg(g.hover)))
                    .child(
                        div()
                            .w(px(18.))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(10.))
                            .pt(px(4.))
                            .child(div().id(SharedString::from(format!("mail-pick-{}", mail.id))).child(super::dbpage::checkbox(g, picked, false)).on_click(self.mail_on(MailAct::Pick(mail.id.clone()), cx)))
                            .when(!mail.read, |d| d.child(div().size(px(7.)).rounded_full().bg(g.accent))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().flex().items_center().gap(px(8.)).line_height(px(17.)).child(line(13., g.text, mail::name_of(&mail.from).to_owned()).flex_1().min_w_0().when(!mail.read, |d| d.font_weight(FontWeight::BOLD))).child(text(11.5, g.muted, mail::short_date(mail.received))))
                            .child(div().flex().items_center().gap(px(6.)).line_height(px(16.)).child(line(12.5, if mail.read { g.muted } else { g.text }, subject).flex_1().min_w_0()).when(mail.attachments > 0, |d| d.child(icon("paperclip", 12., g.muted))))
                            .child(line(11.5, with_alpha_hsla(g.muted, 0.8), mail.text.clone()).line_height(px(15.))),
                    )
                    .on_click(self.mail_on(MailAct::Open(mail.id.clone()), cx))
                    .into_any_element()
            })
            .collect();
        div().id(SharedString::from(format!("mail-list-{}", m.page))).flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(2.)).children(rows).into_any_element()
    }

    /// The image `src` of the mail shown: one it carries (cid:, data:), or one from the web, fetched once.
    fn mail_picture(&mut self, src: &str, cx: &mut Context<Self>) -> Option<(Option<Arc<RenderImage>>, (f32, f32), bool)> {
        let waker = cx.global::<super::Shared>().waker.clone();
        let m = self.mail_ui_mut()?;
        let opened = m.opened.as_ref()?;
        if !m.images.contains_key(src) {
            let img = if let Some(cid) = src.strip_prefix("cid:") {
                let cid = cid.trim_matches(['<', '>']);
                opened.attachments.iter().find(|a| a.cid.as_deref() == Some(cid)).and_then(|a| picture_of(&a.bytes)).unwrap_or(Img::Failed)
            } else if let Some(data) = src.strip_prefix("data:") {
                let bytes = data.split_once(',').and_then(|(kind, b)| if kind.ends_with(";base64") { mail_parser::decoders::base64::base64_decode(b.trim().as_bytes()) } else { None });
                bytes.and_then(|b| picture_of(&b)).unwrap_or(Img::Failed)
            } else if src.starts_with("http://") || src.starts_with("https://") || src.starts_with("//") {
                let url = if src.starts_with("//") { format!("https:{src}") } else { src.to_owned() };
                let slot: Fetch = Arc::new(Mutex::new(None));
                let s = slot.clone();
                let _ = std::thread::Builder::new().name("mail-image".into()).spawn(move || {
                    let agent = ureq::config::Config::builder().timeout_global(Some(std::time::Duration::from_secs(15))).build().new_agent();
                    let bytes = agent.get(&url).call().ok().and_then(|mut r| r.body_mut().with_config().limit(15 * 1024 * 1024).read_to_vec().ok());
                    *s.lock().unwrap() = Some(bytes);
                    waker.request_repaint();
                });
                Img::Loading(slot)
            } else {
                Img::Failed
            };
            m.images.insert(src.to_owned(), img);
        }
        let finished = match m.images.get(src) {
            Some(Img::Loading(slot)) => slot.lock().unwrap().take(),
            _ => None,
        };
        if let Some(done) = finished {
            m.images.insert(src.to_owned(), done.and_then(|b| picture_of(&b)).unwrap_or(Img::Failed));
        }
        match m.images.get(src) {
            Some(Img::Ready(i, size)) => Some((Some(i.clone()), *size, false)),
            Some(Img::Loading(_)) => Some((None, (0., 0.), true)),
            _ => None,
        }
    }

    /// The mail read: who, when, its tabs, its attachments.
    fn mail_read(&mut self, g: &Glass, back: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let Some(m) = self.mail_ui() else { return div().into_any_element() };
        let Some(o) = m.opened.as_ref() else {
            return div().pt(px(60.)).flex().flex_col().items_center().gap(px(8.)).child(icon("mail", 40., with_alpha_hsla(g.muted, 0.5))).child(text(13., g.muted, t.mail_pick)).into_any_element();
        };
        let tab = m.tab;
        let subject = if o.subject.is_empty() { t.mail_no_subject.to_owned() } else { o.subject.clone() };
        let mut fields: Vec<(&str, String)> = vec![(t.mail_from, o.from.clone()), (t.mail_to, o.to.join(", ")), (t.mail_cc, o.cc.join(", ")), (t.mail_reply_to, o.reply_to.join(", "))];
        // The envelope's recipients, when they aren't the headers' (the Bcc ones).
        let listed: Vec<String> = o.to.iter().chain(&o.cc).map(|a| mail::address_of(a).to_lowercase()).collect();
        let hidden: Vec<&String> = o.envelope.iter().filter(|e| !listed.contains(&e.to_lowercase())).collect();
        if !hidden.is_empty() {
            fields.push((t.mail_bcc, hidden.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")));
        }
        fields.push((t.mail_date, o.date.clone()));
        let tabs: Vec<(ViewTab, &'static str)> = [(ViewTab::Preview, t.mail_tab_preview, true), (ViewTab::Text, t.mail_tab_text, o.text.is_some()), (ViewTab::Html, t.mail_tab_html, o.html.is_some()), (ViewTab::Headers, t.mail_tab_headers, true), (ViewTab::Source, t.mail_tab_source, true)]
            .into_iter()
            .filter(|x| x.2)
            .map(|(tab, label, _)| (tab, label))
            .collect();
        let files: Vec<(usize, String, String)> = o.attachments.iter().enumerate().filter(|(_, a)| !a.inline).map(|(k, a)| (k, format!("{}  ·  {}", a.name, crate::files::format_size(a.bytes.len() as u64, t)), format!("{} — {}", a.mime, t.mail_save))).collect();
        let code = match tab {
            ViewTab::Text => Some(o.text.clone().unwrap_or_default()),
            ViewTab::Html => Some(mail::clip(o.html.as_deref().unwrap_or_default())),
            ViewTab::Headers => Some(o.headers.clone()),
            ViewTab::Source => Some(o.source.clone()),
            ViewTab::Preview => None,
        };
        let id = o.id.clone();
        let field_rows: Vec<AnyElement> = fields.into_iter().filter(|(_, v)| !v.is_empty()).map(|(name, value)| div().flex().gap(px(6.)).child(div().flex_none().text_size(px(12.)).text_color(g.muted).child(format!("{name} :"))).child(div().flex_1().min_w_0().text_size(px(12.5)).text_color(g.text).child(self.select_text(&value, cx))).into_any_element()).collect();
        let seg_items: Vec<(&'static str, bool)> = tabs.iter().map(|(k, l)| (*l, *k == tab)).collect();
        let tab_list: Vec<ViewTab> = tabs.iter().map(|x| x.0).collect();
        let seg = super::forge::segmented(
            g,
            "mail-tabs",
            &seg_items,
            cx.listener(move |this, i: &usize, window, cx| {
                if let Some(tab) = tab_list.get(*i) {
                    this.mail_act(MailAct::Tab(*tab), window, cx);
                }
            }),
        );
        let danger = crate::ui::colors::danger();
        let head = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().flex().items_center().gap(px(8.)).when(back, |d| d.child(super::trackpage::quiet(g, "mail-back", t.mail_back).on_click(self.mail_on(MailAct::Close, cx)))).child(div().flex_1().min_w_0().text_size(px(17.)).font_weight(FontWeight::BOLD).text_color(g.text).child(subject)))
            .children(field_rows)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .mt(px(6.))
                    .child(div().flex_none().child(seg))
                    .child(div().flex_1())
                    .child(super::trackpage::quiet(g, "mail-browser", &format!("↗ {}", t.mail_open_browser)).h(px(24.)).on_click(self.mail_on(MailAct::Browser, cx)))
                    .child(super::dbpage::icon_button(g, "mail-reveal", "folder", t.mail_reveal).on_click(self.mail_on(MailAct::Reveal, cx)))
                    .child(super::trackpage::link("mail-unread-open", t.mail_mark_unread, g.text).on_click(self.mail_on(MailAct::UnreadOpen, cx)))
                    .child(super::trackpage::link("mail-delete-open", t.delete, danger).ml(px(8.)).on_click(self.mail_on(MailAct::DeleteOpen, cx))),
            )
            .when(!files.is_empty(), |d| {
                d.child(div().flex().flex_wrap().items_center().gap(px(6.)).mt(px(4.)).child(icon("paperclip", 13., g.muted)).children(files.into_iter().map(|(k, label, tip)| super::trackpage::quiet(g, SharedString::from(format!("mail-file-{k}")), &label).h(px(24.)).tooltip(super::tree::tooltip(tip)).on_click(self.mail_on(MailAct::Save(k), cx)))))
            });
        let content: AnyElement = match code {
            Some(code) => div().p(px(4.)).font_family(crate::ui::pane::mono_font()).text_size(px(12.)).text_color(g.text).child(self.select_text(&code, cx)).into_any_element(),
            None => self.mail_paper(cx),
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(head)
            .child(div().id(SharedString::from(format!("mail-view-{id}-{}", tab as u8))).flex_1().min_h_0().overflow_y_scroll().child(content))
            .into_any_element()
    }

    /// The mail's HTML (or its text) drawn on white paper.
    fn mail_paper(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let Some(blocks) = self.mail_ui().and_then(|m| m.opened.as_ref()).map(|o| o.blocks.iter().map(BlockView::of).collect::<Vec<_>>()) else { return div().into_any_element() };
        let mut out: Vec<AnyElement> = Vec::new();
        if blocks.is_empty() {
            out.push(div().text_color(rgb(0x888888)).child(t.mail_no_text).into_any_element());
        }
        let mut loading = false;
        for (k, block) in blocks.into_iter().enumerate() {
            match block {
                BlockView::Rule => out.push(div().my(px(6.)).h(px(1.)).bg(rgb(0xdddddd)).into_any_element()),
                BlockView::Para { pieces, align, pad, quote } => {
                    let mut col = div().flex().flex_col().gap(px(4.)).pl(px(pad)).mb(px(8.));
                    if quote {
                        col = col.border_l_3().border_color(rgb(0xcccccc)).pl(px(pad + 7.));
                    }
                    for (j, piece) in pieces.into_iter().enumerate() {
                        col = col.child(match piece {
                            Piece::Text(runs) => text_runs(SharedString::from(format!("mail-p-{k}-{j}")), &runs, align),
                            Piece::Image { src, alt, width, height, link } => {
                                let picture = self.mail_picture(&src, cx);
                                loading |= picture.as_ref().is_some_and(|p| p.2);
                                image_view(SharedString::from(format!("mail-i-{k}-{j}")), picture, &alt, width, height, link, align)
                            }
                        });
                    }
                    out.push(col.into_any_element());
                }
            }
        }
        if loading {
            cx.global::<super::Shared>().waker.request_repaint_after(std::time::Duration::from_millis(150));
        }
        div().bg(rgb(PAPER)).rounded(px(10.)).px(px(26.)).py(px(22.)).text_color(rgb(INK)).flex().flex_col().children(out).into_any_element()
    }
}

/// A paragraph's runs owned, to draw while the window is borrowed.
enum Piece {
    Text(Vec<(String, Style, bool)>),
    Image { src: String, alt: String, width: Option<f32>, height: Option<f32>, link: Option<String> },
}

enum BlockView {
    Rule,
    Para { pieces: Vec<Piece>, align: TextAlign, pad: f32, quote: bool },
}

impl BlockView {
    fn of(block: &Block) -> Self {
        match block {
            Block::Rule => BlockView::Rule,
            Block::Para { runs, align, indent, quote } => {
                let mut pieces = Vec::new();
                let mut current: Vec<(String, Style, bool)> = Vec::new();
                for run in runs {
                    match run {
                        Run::Text(text, style) => current.push((text.clone(), style.clone(), false)),
                        Run::Break => current.push(("\n".into(), Style::default(), true)),
                        Run::Image { src, alt, width, height, link } => {
                            if !current.is_empty() {
                                pieces.push(Piece::Text(std::mem::take(&mut current)));
                            }
                            pieces.push(Piece::Image { src: src.clone(), alt: alt.clone(), width: *width, height: *height, link: link.clone() });
                        }
                    }
                }
                if !current.is_empty() {
                    pieces.push(Piece::Text(current));
                }
                BlockView::Para { pieces, align: *align, pad: *indent as f32 * 22.0, quote: *quote > 0 }
            }
        }
    }
}

/// Text runs as one wrapped text: their styles, their links clickable.
fn text_runs(id: SharedString, runs: &[(String, Style, bool)], align: TextAlign) -> AnyElement {
    if runs.iter().all(|(t, _, brk)| *brk || t.trim().is_empty()) {
        return div().into_any_element();
    }
    let mut text = String::new();
    let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
    let mut links: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut size = mailhtml::BASE;
    let mut first = true;
    for (t, style, _) in runs {
        let t = if first { t.trim_start() } else { t.as_str() };
        first = false;
        if t.is_empty() {
            continue;
        }
        // Mails written for white paper: a light text keeps its dark background (a button),
        // otherwise backgrounds are left out (they would stripe the text).
        let ink = ecolor::Color32::from_rgb(0x22, 0x22, 0x22);
        let mut color = style.color.unwrap_or(if style.link.is_some() { ecolor::Color32::from_rgb(0x1a, 0x5f, 0xd0) } else { ink });
        let bg = style.bg.filter(|bg| luminance(*bg) < 0.75 || luminance(color) > 0.7);
        if bg.is_none() && luminance(color) > 0.8 {
            color = ink;
        }
        let padded;
        let t = if bg.is_some() && style.link.is_some() {
            padded = format!("\u{2002}{}\u{2002}", t.trim());
            padded.as_str()
        } else {
            t
        };
        if let Some(s) = style.size {
            size = size.max(s);
        }
        let range = text.len()..text.len() + t.len();
        text.push_str(t);
        let mut h = HighlightStyle { color: Some(hsla_of(color)), ..Default::default() };
        if style.bold {
            h.font_weight = Some(FontWeight::BOLD);
        }
        if style.italic {
            h.font_style = Some(FontStyle::Italic);
        }
        if let Some(bg) = bg {
            h.background_color = Some(hsla_of(bg));
        }
        if style.underline {
            h.underline = Some(UnderlineStyle { thickness: px(1.), color: Some(hsla_of(color)), wavy: false });
        }
        if style.strike {
            h.strikethrough = Some(StrikethroughStyle { thickness: px(1.), color: Some(hsla_of(color)) });
        }
        highlights.push((range.clone(), h));
        if let Some(link) = &style.link {
            links.push((range, link.clone()));
        }
    }
    let ranges: Vec<std::ops::Range<usize>> = links.iter().map(|(r, _)| r.clone()).collect();
    let targets: Vec<String> = links.iter().map(|(_, l)| l.clone()).collect();
    let tips = targets.clone();
    let styled = StyledText::new(text).with_highlights(highlights);
    let interactive = InteractiveText::new(id, styled)
        .on_click(ranges, move |ix, _, _| {
            if let Some(link) = targets.get(ix) {
                open_link(link);
            }
        })
        .tooltip(move |ix, _, cx| tips.get(ix).map(|l| cx.new(|_| super::panebar::Tip(l.clone().into())).into()));
    div()
        .w_full()
        .text_size(px(size))
        .line_height(px(size * 1.45))
        .map(|d| match align {
            TextAlign::Left => d,
            TextAlign::Center => d.text_center(),
            TextAlign::Right => d.text_right(),
        })
        .child(interactive)
        .into_any_element()
}

/// An image as the mail asks (one side given: the other follows), never wider than the page.
fn image_view(id: SharedString, picture: Option<(Option<Arc<RenderImage>>, (f32, f32), bool)>, alt: &str, width: Option<f32>, height: Option<f32>, link: Option<String>, align: TextAlign) -> AnyElement {
    let (image, natural) = match picture {
        Some((image, natural, loading)) if image.is_some() || loading => (image, if loading { (width.unwrap_or(120.0), height.unwrap_or(60.0)) } else { natural }),
        _ => {
            if alt.is_empty() {
                return div().into_any_element();
            }
            (None, (0., 0.))
        }
    };
    let (w, h) = match (width, height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) if natural.0 > 0.0 => (w, w * natural.1 / natural.0),
        (None, Some(h)) if natural.1 > 0.0 => (h * natural.0 / natural.1, h),
        _ => natural,
    };
    let el: AnyElement = match image {
        Some(i) => img(i).w(px(w)).h(px(h)).max_w_full().into_any_element(),
        None if w == 0.0 => div().text_size(px(12.5)).text_color(rgb(0x777777)).child(format!("🖼 {alt}")).into_any_element(),
        None => div().w(px(w)).h(px(h)).max_w_full().rounded(px(4.)).bg(rgb(0xeeeeee)).flex().items_center().justify_center().text_size(px(12.)).text_color(rgb(0x888888)).child(alt.to_owned()).into_any_element(),
    };
    let wrapped = div().id(id).flex_none().child(el).when_some(link, |d, link| {
        let tip = link.clone();
        d.cursor_pointer().tooltip(super::tree::tooltip(tip)).on_click(move |_, _, _| open_link(&link))
    });
    div()
        .w_full()
        .flex()
        .map(|d| match align {
            TextAlign::Left => d,
            TextAlign::Center => d.justify_center(),
            TextAlign::Right => d.justify_end(),
        })
        .child(wrapped)
        .into_any_element()
}
