//! The Claude of the dock: its button, left of the dock, opens a popup where Claude is asked anything
//! (a question, something to do on the computer), in the account chosen, with the history of these
//! conversations (see `crate::assistant`, which runs Claude Code).

use std::path::PathBuf;
use std::time::Duration;

use gpui::{AnyElement, BoxShadow, ClickEvent, Context, Entity, FontWeight, MouseButton, Pixels, Point, ScrollHandle, SharedString, Subscription, Window, div, point, prelude::*, px};

use super::{Shell, glass_panel, with_alpha_hsla};
use crate::assistant::{Chat, Event, Item};
use crate::claude::Session;
use crate::ui::Look;
use crate::ui::colors;
use crate::ui::textarea::{AreaEvent, TextArea};
use crate::ui::noteedit::{NoteEditor, NoteEvent};

const WIDTH: f32 = 470.;

pub(super) struct Assistant {
    /// The popup shown (the conversation goes on while it is closed).
    open: bool,
    /// Where its button was pressed: the popup under it.
    at: Point<Pixels>,
    /// The accounts on this computer (as `claude::local_roots`), and the one asked.
    roots: Vec<Option<PathBuf>>,
    root: Option<PathBuf>,
    /// The history shown in place of the conversation; read as it opens.
    history_shown: bool,
    history: Option<Vec<Session>>,
    /// The conversation shown: its id once Claude Code gave it, what was said.
    session: Option<String>,
    items: Vec<Item>,
    /// The answers' views (Markdown), by item.
    views: Vec<Option<Entity<NoteEditor>>>,
    chat: Option<Chat>,
    /// Claude is answering.
    busy: bool,
    polling: bool,
    error: Option<String>,
    input: Entity<TextArea>,
    scroll: ScrollHandle,
    subs: Vec<Subscription>,
    /// The tools unfolded (their command and result shown), by item.
    unfolded: std::collections::HashSet<usize>,
    /// The files going with the next message (copied in `attachments_dir`), and why one could not be.
    attached: Vec<PathBuf>,
    /// Taking all the room beside the island and under the header, rather than a popup.
    wide: bool,
}

/// An account's name, as shown.
pub(super) fn label(root: Option<&PathBuf>) -> String {
    match root {
        Some(dir) => crate::claude::account_label(dir),
        None => crate::claude::config_dir().map(|d| crate::claude::account_label(&d)).unwrap_or_else(|| "claude".to_owned()),
    }
}

impl Assistant {
    /// The popup shown (it lives on, closed, with its conversation).
    pub(super) fn is_open(&self) -> bool {
        self.open
    }
}

impl Shell {
    /// Claude's window open and taking the room of the panes.
    pub(super) fn assistant_wide(&self) -> bool {
        self.assistant.as_ref().is_some_and(|a| a.open && a.wide)
    }

    /// The button left of the dock: Claude's mark.
    pub(super) fn assistant_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let open = self.assistant.as_ref().is_some_and(|a| a.open);
        super::bare_panel(&g)
            .id("assistant-button")
            .size(px(if g.obsidian { 36. } else { 44. }))
            .flex_none()
            .when(!g.obsidian, |d| d.rounded_full())
            .when(g.obsidian, |d| d.rounded(px(8.)))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(open, |d| d.bg(with_alpha_hsla(g.accent, 0.25)))
            .when(!open, |d| d.hover(|s| s.bg(g.hover)))
            .tooltip(super::tree::tooltip(t.assistant_tip))
            // On a click (a press may start dragging the button elsewhere in the header).
            .on_click(cx.listener(|this, ev: &ClickEvent, window, cx| this.toggle_assistant(ev.position(), window, cx)))
            .child(super::claudelist::claude_mark(19.))
    }

    fn toggle_assistant(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.assistant.as_ref().is_some_and(|a| a.open) {
            self.close_assistant(window, cx);
            return;
        }
        if self.assistant.is_none() {
            let t = self.config.settings.language.strings();
            let input = cx.new(|cx| {
                let mut area = TextArea::new(t.assistant_hint, cx);
                area.enter_submits = true;
                area.auto_height = Some((1, 8));
                area
            });
            let sub = cx.subscribe_in(&input, window, |this, _, ev: &AreaEvent, window, cx| match ev {
                AreaEvent::Submit => this.assistant_send(window, cx),
                AreaEvent::Cancel => this.close_assistant(window, cx),
                AreaEvent::PastedImage(png) => this.assistant_keep(Vec::new(), Some(png.clone()), cx),
                AreaEvent::Changed => cx.notify(),
            });
            let roots = crate::claude::local_roots();
            let wanted = &self.config.settings.assistant_account;
            let root = roots.iter().find(|r| !wanted.is_empty() && label(r.as_ref()) == *wanted).cloned().unwrap_or(None);
            self.assistant = Some(Assistant {
                open: false,
                at,
                roots,
                root,
                history_shown: false,
                history: None,
                session: None,
                items: Vec::new(),
                views: Vec::new(),
                chat: None,
                busy: false,
                polling: false,
                error: None,
                input,
                scroll: ScrollHandle::new(),
                subs: vec![sub],
                unfolded: Default::default(),
                attached: Vec::new(),
                wide: false,
            });
        }
        let Some(a) = self.assistant.as_mut() else { return };
        a.open = true;
        a.at = at;
        a.roots = crate::claude::local_roots();
        let focus = a.input.read(cx).focus.clone();
        window.focus(&focus);
        a.scroll.scroll_to_bottom();
        cx.notify();
    }

    fn close_assistant(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(a) = self.assistant.as_mut() {
            a.open = false;
        }
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// A new conversation, in account `root`.
    fn assistant_new(&mut self, root: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = self.assistant.as_mut() else { return };
        let account = if root.is_some() { label(root.as_ref()) } else { String::new() };
        a.root = root;
        a.chat = None;
        a.session = None;
        a.items.clear();
        a.views.clear();
        a.unfolded.clear();
        a.busy = false;
        a.error = None;
        a.history_shown = false;
        let focus = a.input.read(cx).focus.clone();
        window.focus(&focus);
        if self.config.settings.assistant_account != account {
            self.config.settings.assistant_account = account;
            self.share_config(cx);
        }
        cx.notify();
    }

    /// The history shown, read again.
    fn assistant_history(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.assistant.as_mut() else { return };
        a.history_shown = !a.history_shown;
        if !a.history_shown {
            cx.notify();
            return;
        }
        a.history = None;
        let roots = a.roots.clone();
        let read = cx.background_executor().spawn(async move { crate::assistant::history(&roots) });
        cx.spawn(async move |this, cx| {
            let list = read.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(a) = this.assistant.as_mut() {
                    a.history = Some(list);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Conversation `id` (of account `root`) shown again, to go on with.
    fn assistant_resume(&mut self, id: String, root: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = self.assistant.as_mut() else { return };
        a.chat = None;
        a.busy = false;
        a.error = None;
        a.history_shown = false;
        a.items = crate::assistant::transcript(root.as_deref(), &id);
        a.views.clear();
        a.unfolded.clear();
        a.root = root;
        a.session = Some(id);
        let focus = a.input.read(cx).focus.clone();
        window.focus(&focus);
        self.assistant_views(cx);
        if let Some(a) = self.assistant.as_ref() {
            a.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    /// The user's message to Claude: Claude Code started for it if it isn't running.
    fn assistant_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.config.settings.language;
        let t = lang.strings();
        let Some(a) = self.assistant.as_mut() else { return };
        let text = a.input.read(cx).text().trim().to_owned();
        if (text.is_empty() && a.attached.is_empty()) || a.busy {
            return;
        }
        a.input.update(cx, |f, cx| f.set_text("", cx));
        // The files: their paths, for Claude to read them (images and PDFs included).
        let files = std::mem::take(&mut a.attached);
        let mut prompt = text.clone();
        if !files.is_empty() {
            prompt.push_str(&format!("\n\n{}\n", t.track_chat_files_prompt));
            for f in &files {
                prompt.push_str(&format!("- {}\n", f.display()));
            }
        }
        let shown = text;
        let text = prompt;
        a.error = None;
        a.history_shown = false;
        // Sent; or, Claude Code gone since (ended, stopped), started again on the same conversation.
        let mut sent = a.chat.as_mut().is_some_and(|c| c.send(&text).is_ok());
        if !sent {
            a.chat = None;
            match Chat::start(a.root.as_deref(), a.session.as_deref(), lang) {
                Ok(mut chat) => {
                    sent = chat.send(&text).is_ok();
                    a.chat = Some(chat);
                }
                Err(e) => a.error = Some(format!("{} ({e})", t.assistant_failed)),
            }
        }
        if !shown.is_empty() {
            a.items.push(Item::User(shown));
            a.views.push(None);
        }
        if !files.is_empty() {
            a.items.push(Item::Files(files));
            a.views.push(None);
        }
        if !sent {
            a.error.get_or_insert_with(|| t.assistant_failed.to_owned());
            cx.notify();
            return;
        }
        a.busy = true;
        a.scroll.scroll_to_bottom();
        if !a.polling {
            a.polling = true;
            cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(60)).await;
                    if !this.update(cx, |this, cx| this.assistant_pump(cx)).unwrap_or(false) {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.notify();
    }

    /// Files picked, or an image pasted: copied in Claude's folder, sent with the next message.
    fn assistant_keep(&mut self, files: Vec<PathBuf>, png: Option<Vec<u8>>, cx: &mut Context<Self>) {
        let Some(a) = self.assistant.as_mut() else { return };
        let Some(dir) = crate::assistant::attachments_dir() else { return };
        let mut kept: Vec<std::io::Result<PathBuf>> = files.iter().map(|f| crate::trackchat::keep_file(&dir, f)).collect();
        if let Some(png) = png {
            kept.push(crate::trackchat::keep_png(&dir, &png));
        }
        for k in kept {
            match k {
                Ok(path) => a.attached.push(path),
                Err(e) => a.error = Some(e.to_string()),
            }
        }
        cx.notify();
    }

    /// The file picker: the files chosen go with the next message.
    fn assistant_pick(&mut self, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = answer.await else { return };
            let _ = this.update(cx, |this, cx| this.assistant_keep(paths, None, cx));
        })
        .detach();
    }

    /// A file taken off the next message (`None`: all of them, and the text too).
    fn assistant_unattach(&mut self, k: Option<usize>, cx: &mut Context<Self>) {
        let Some(a) = self.assistant.as_mut() else { return };
        let gone: Vec<PathBuf> = match k {
            Some(k) if k < a.attached.len() => vec![a.attached.remove(k)],
            Some(_) => Vec::new(),
            None => {
                a.input.update(cx, |f, cx| f.set_text("", cx));
                std::mem::take(&mut a.attached)
            }
        };
        for f in gone {
            let _ = std::fs::remove_file(f);
        }
        cx.notify();
    }

    /// Claude stopped in its answer (its process ended: the next message takes the conversation up again).
    fn assistant_stop(&mut self, cx: &mut Context<Self>) {
        if let Some(a) = self.assistant.as_mut() {
            a.chat = None;
            a.busy = false;
        }
        cx.notify();
    }

    /// What Claude Code told, taken in. False once there is nothing more to wait for.
    fn assistant_pump(&mut self, cx: &mut Context<Self>) -> bool {
        let t = self.config.settings.language.strings();
        let Some(a) = self.assistant.as_mut() else { return false };
        let events = a.chat.as_ref().map(Chat::poll).unwrap_or_default();
        let changed = !events.is_empty();
        for event in events {
            match event {
                Event::Session(id) => a.session = Some(id),
                Event::TextStart => a.items.push(Item::Text(String::new())),
                Event::Delta(more) => match a.items.last_mut() {
                    Some(Item::Text(text)) => text.push_str(&more),
                    _ => a.items.push(Item::Text(more)),
                },
                Event::Tool(tool) => a.items.push(Item::Tool(tool)),
                Event::ToolResult(id, out, failed) => {
                    if let Some(Item::Tool(tool)) = a.items.iter_mut().rev().find(|i| matches!(i, Item::Tool(t) if t.id == id)) {
                        tool.output = Some((out, failed));
                    }
                }
                Event::Done(why) => {
                    a.busy = false;
                    a.error = why;
                }
                Event::Ended(why) => {
                    a.chat = None;
                    if a.busy {
                        a.busy = false;
                        a.error = Some(if why.is_empty() { t.assistant_failed.to_owned() } else { why });
                    }
                }
            }
        }
        let keep = a.busy && a.chat.is_some();
        if !keep {
            a.polling = false;
            a.busy = false;
        }
        if changed {
            // Followed down only when already at the bottom: scrolled up to read, left there.
            let (offset, max) = (-f32::from(a.scroll.offset().y), f32::from(a.scroll.max_offset().height));
            if offset >= max - 24. {
                a.scroll.scroll_to_bottom();
            }
            self.assistant_views(cx);
            cx.notify();
        }
        keep
    }

    /// The answers' views made or brought up to date.
    fn assistant_views(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.assistant.as_mut() else { return };
        a.views.resize(a.items.len(), None);
        for (k, item) in a.items.iter().enumerate() {
            let Item::Text(text) = item else { continue };
            match &a.views[k] {
                Some(view) => {
                    if view.read(cx).text() != text {
                        view.update(cx, |e, cx| e.set_text(text.clone(), false, cx));
                    }
                }
                None => {
                    let view = cx.new(|cx| NoteEditor::compact(cx, text, true, ""));
                    a.subs.push(cx.subscribe(&view, |_, _, ev: &NoteEvent, _| {
                        if let NoteEvent::Open(url) = ev
                            && (url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:"))
                        {
                            crate::terminal::links::open(url);
                        }
                    }));
                    a.views[k] = Some(view);
                }
            }
        }
    }

    pub(super) fn assistant_layer(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let a = self.assistant.as_ref().filter(|a| a.open)?;
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let vp = window.viewport_size();
        // A popup under its button; wide, where the panes are (the island and the header stay).
        let (x, y, width, height) = if a.wide {
            let left = if self.island_shown { super::GAP * 2. + self.island_w() } else { super::GAP };
            let top = super::GAP * 2. + self.header_h();
            (px(left), px(top), (vp.width - px(left + super::GAP)).max(px(WIDTH)), (vp.height - px(top + super::GAP)).max(px(240.)))
        } else {
            let x = (a.at.x - px(WIDTH / 2.)).max(px(8.)).min(vp.width - px(WIDTH + 8.));
            let y = a.at.y + px(30.);
            (x, y, px(WIDTH), (vp.height - y - px(16.)).min(px(640.)))
        };
        let icon = |id: &'static str, glyph: &'static str, tip: &'static str, on: bool| {
            div()
                .id(id)
                .size(px(28.))
                .flex_none()
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .tooltip(super::tree::tooltip(tip))
                .when(on, |d| d.bg(g.picked))
                .hover(|s| s.bg(g.hover))
                .child(crate::ui::icons::icon(glyph, 15., g.text))
        };

        // The header: Claude, the accounts, the history, a new conversation, closing.
        let mut header = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(4.))
            .child(super::claudelist::claude_mark(17.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child("Claude"));
        if a.roots.len() > 1 {
            let mut pills = div().flex().gap(px(4.)).ml(px(6.));
            for (k, root) in a.roots.iter().enumerate() {
                let picked = *root == a.root;
                let r = root.clone();
                pills = pills.child(
                    div()
                        .id(("as-account", k))
                        .px(px(8.))
                        .py(px(2.))
                        .rounded_full()
                        .text_size(px(11.5))
                        .cursor_pointer()
                        .when(picked, |d| d.bg(with_alpha_hsla(g.accent, 0.2)).text_color(g.accent))
                        .when(!picked, |d| d.text_color(g.muted).hover(|s| s.bg(g.hover)))
                        .tooltip(super::tree::tooltip(t.assistant_account_tip))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            if this.assistant.as_ref().is_some_and(|a| a.root != r) {
                                this.assistant_new(r.clone(), window, cx);
                            }
                        }))
                        .child(label(root.as_ref())),
                );
            }
            header = header.child(pills);
        }
        let root = a.root.clone();
        header = header
            .child(div().flex_1())
            .child(icon("as-history", "clock", t.assistant_history, a.history_shown).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.assistant_history(cx))))
            .child(icon("as-new", "plus", t.claude_history_new, false).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.assistant_new(root.clone(), window, cx))))
            .child(icon("as-wide", if a.wide { "minimize" } else { "maximize" }, if a.wide { t.assistant_narrow } else { t.assistant_wide }, false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(a) = this.assistant.as_mut() {
                    a.wide = !a.wide;
                }
                cx.notify();
            })))
            .child(icon("as-close", "x", t.close, false).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.close_assistant(window, cx))));

        // The body: the history, or the conversation.
        let mut body: Vec<AnyElement> = Vec::new();
        if a.history_shown {
            match &a.history {
                None => body.push(div().px(px(10.)).py(px(8.)).text_size(px(12.5)).text_color(g.muted).child(t.claude_history_loading).into_any_element()),
                Some(list) if list.is_empty() => body.push(div().px(px(10.)).py(px(8.)).text_size(px(12.5)).text_color(g.muted).child(t.claude_history_none).into_any_element()),
                Some(list) => {
                    for (k, s) in list.iter().enumerate() {
                        let (id, root) = (s.id.clone(), s.root.clone());
                        body.push(
                            div()
                                .id(("as-session", k))
                                .h(px(32.))
                                .px(px(10.))
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap(px(8.))
                                .rounded(px(8.))
                                .text_size(px(13.))
                                .cursor_pointer()
                                .when(a.session.as_deref() == Some(s.id.as_str()), |d| d.bg(g.picked))
                                .hover(|s| s.bg(g.hover))
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.assistant_resume(id.clone(), root.clone(), window, cx)))
                                .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(s.title.clone()))
                                .when(a.roots.len() > 1, |d| {
                                    d.child(div().flex_none().px(px(6.)).py(px(1.)).rounded(px(5.)).text_size(px(11.)).bg(with_alpha_hsla(g.accent, 0.15)).text_color(g.accent).child(label(s.root.as_ref())))
                                })
                                .child(div().flex_none().text_size(px(11.5)).text_color(g.muted).child(crate::i18n::ago(s.modified, t)))
                                .into_any_element(),
                        );
                    }
                }
            }
        } else {
            if a.items.is_empty() {
                body.push(div().px(px(12.)).py(px(24.)).text_size(px(13.)).text_color(g.muted).text_center().child(t.assistant_empty).into_any_element());
            }
            for (k, item) in a.items.iter().enumerate() {
                match item {
                    Item::User(text) => body.push(
                        div()
                            .w_full()
                            .flex()
                            .flex_none()
                            .justify_end()
                            .pl(px(48.))
                            .child(div().min_w_0().px(px(12.)).py(px(8.)).rounded(px(14.)).bg(with_alpha_hsla(g.accent, 0.18)).text_size(px(13.5)).whitespace_normal().child(text.clone()))
                            .into_any_element(),
                    ),
                    // Sent with the message: the images seen, the others by their name; any opened on a click.
                    Item::Files(files) => body.push(
                        div()
                            .w_full()
                            .flex()
                            .flex_none()
                            .flex_wrap()
                            .justify_end()
                            .gap(px(6.))
                            .pl(px(48.))
                            .children(files.iter().enumerate().map(|(i, f)| {
                                let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                                let image = f.extension().and_then(|e| e.to_str()).is_some_and(|e| ["png", "jpg", "jpeg", "gif", "webp", "bmp"].contains(&e.to_ascii_lowercase().as_str()));
                                let here = f.exists();
                                let path = f.clone();
                                let item = div()
                                    .id(SharedString::from(format!("as-file-{k}-{i}")))
                                    .cursor_pointer()
                                    .tooltip(super::tree::tooltip(name.clone()))
                                    .on_click(move |_: &ClickEvent, _, _| crate::openwith::open(&path));
                                if image && here {
                                    item.rounded(px(12.)).overflow_hidden().border_1().border_color(g.edge).hover(|s| s.opacity(0.85)).child(gpui::img(f.clone()).max_w(px(240.)).max_h(px(180.)).object_fit(gpui::ObjectFit::Contain)).into_any_element()
                                } else {
                                    item.flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .px(px(10.))
                                        .py(px(6.))
                                        .rounded(px(12.))
                                        .bg(with_alpha_hsla(g.accent, 0.18))
                                        .hover(|s| s.bg(with_alpha_hsla(g.accent, 0.28)))
                                        .text_size(px(12.5))
                                        .when(!here, |d| d.opacity(0.5))
                                        .child(crate::ui::icons::icon("paperclip", 13., g.muted))
                                        .child(div().max_w(px(260.)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(name))
                                        .into_any_element()
                                }
                            }))
                            .into_any_element(),
                    ),
                    Item::Text(text) if text.trim().is_empty() => {}
                    Item::Text(_) => {
                        if let Some(Some(view)) = a.views.get(k) {
                            body.push(div().w_full().flex_none().child(view.clone()).into_any_element());
                        }
                    }
                    Item::Tool(tool) => {
                        let unfolded = a.unfolded.contains(&k);
                        let mark = match &tool.output {
                            Some((_, true)) => div().text_color(colors::danger()).child("✕"),
                            _ => div().child(if unfolded { "⌄" } else { "›" }),
                        };
                        let mut row = div().flex_none().flex().flex_col().gap(px(4.)).child(
                            div()
                                .id(("as-tool", k))
                                .flex()
                                .gap(px(6.))
                                .px(px(10.))
                                .py(px(2.))
                                .rounded(px(8.))
                                .cursor_pointer()
                                .hover(|s| s.bg(g.hover).text_color(g.text))
                                .text_size(px(12.))
                                .text_color(g.muted)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    if let Some(a) = this.assistant.as_mut()
                                        && !a.unfolded.remove(&k)
                                    {
                                        a.unfolded.insert(k);
                                    }
                                    cx.notify();
                                }))
                                .child(mark)
                                .child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(tool.label.clone())),
                        );
                        if unfolded {
                            let code = |text: String, color: gpui::Hsla| div().font_family(crate::ui::pane::mono_font()).text_size(px(11.5)).text_color(color).child(text);
                            let mut detail = div().mx(px(10.)).p(px(10.)).rounded(px(10.)).bg(gpui::hsla(0., 0., 0., 0.28)).border_1().border_color(g.edge).flex().flex_col().gap(px(8.)).child(code(tool.input.clone(), g.text));
                            if let Some((out, failed)) = &tool.output
                                && !out.is_empty()
                            {
                                detail = detail.child(div().h(px(1.)).bg(g.edge)).child(code(out.clone(), if *failed { colors::danger() } else { g.muted }));
                            }
                            row = row.child(detail);
                        }
                        body.push(row.into_any_element());
                    }
                }
            }
            let streaming = matches!(a.items.last(), Some(Item::Text(text)) if !text.is_empty());
            if a.busy && !streaming {
                body.push(div().px(px(10.)).text_size(px(12.5)).text_color(g.muted).child(t.teams_claude_thinking).into_any_element());
            }
            if let Some(e) = &a.error {
                body.push(div().px(px(10.)).text_size(px(12.5)).text_color(colors::danger()).child(e.clone()).into_any_element());
            }
        }

        // The question asked: sent with Enter; Claude stopped while it answers.
        let busy = a.busy;
        let send = div()
            .id("as-send")
            .size(px(30.))
            .flex_none()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .bg(if busy { g.picked } else { g.accent })
            .hover(|s| s.opacity(0.85))
            .tooltip(super::tree::tooltip(if busy { t.assistant_stop } else { t.assistant_send }))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| if busy { this.assistant_stop(cx) } else { this.assistant_send(window, cx) }))
            .child(crate::ui::icons::icon(if busy { "pause" } else { "arrow-up" }, 15., if busy { g.text } else { g.on_accent }));
        let has_draft = !a.attached.is_empty() || !a.input.read(cx).text().trim().is_empty();
        // A small round button of the message's bar.
        let round = |id: &'static str, icon: &'static str, tip: &'static str| {
            div()
                .id(id)
                .size(px(30.))
                .flex_none()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(g.hover))
                .tooltip(super::tree::tooltip(tip))
                .child(crate::ui::icons::icon(icon, 15., g.muted))
        };
        let input = div()
            .flex()
            .flex_none()
            .items_end()
            .gap(px(8.))
            .pl(px(5.))
            .pr(px(5.))
            .py(px(5.))
            .rounded(px(20.))
            .bg(g.picked)
            .border_1()
            .border_color(g.edge)
            .text_size(px(13.5))
            .child(round("as-attach", "plus", t.assistant_attach).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.assistant_pick(cx))))
            .child(div().flex_1().min_w_0().py(px(4.)).child(a.input.clone()))
            .when(has_draft, |d| d.child(round("as-clear", "x", t.assistant_clear).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.assistant_unattach(None, cx)))))
            .child(send);
        // The files going with the next message, each with its ×.
        let files = (!a.attached.is_empty()).then(|| {
            div().flex().flex_wrap().flex_none().gap(px(6.)).px(px(4.)).children(a.attached.iter().enumerate().map(|(k, f)| {
                let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(10.))
                    .pr(px(4.))
                    .py(px(3.))
                    .rounded_full()
                    .bg(g.hover)
                    .border_1()
                    .border_color(g.edge)
                    .text_size(px(12.))
                    .text_color(g.text)
                    .child(crate::ui::icons::icon("paperclip", 12., g.muted))
                    .child(div().max_w(px(220.)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(name))
                    .child(
                        div()
                            .id(("as-unattach", k))
                            .size(px(18.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(g.picked))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.assistant_unattach(Some(k), cx)))
                            .child(crate::ui::icons::icon("x", 11., g.muted)),
                    )
            }))
        });

        Some(
            div()
                .id("assistant-veil")
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_assistant(window, cx)))
                .child(
                    glass_panel(&g)
                        .id("assistant")
                        .absolute()
                        .left(x)
                        .top(y)
                        .w(width)
                        .h(height)
                        .p(px(10.))
                        .rounded(px(18.))
                        // Wide, glass as the pages (the panes under it not drawn); a popup, nearly opaque over them.
                        .when(!a.wide, |d| d.bg(with_alpha_hsla(g.panel, 0.98)).shadow(vec![BoxShadow { color: gpui::hsla(0., 0., 0., 0.4), offset: point(px(0.), px(16.)), blur_radius: px(40.), spread_radius: px(0.) }]))
                        .when(a.wide, |d| d.rounded(px(20.)))
                        .text_color(g.text)
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(header)
                        .child(
                            div()
                                .id(SharedString::from("as-body"))
                                .track_scroll(&a.scroll)
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .children(body),
                        )
                        .children(files)
                        .child(input),
                )
                .into_any_element(),
        )
    }
}
