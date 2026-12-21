//! The "Claude" tab of a tracked project's page: a conversation with Claude Code in the folder of the
//! profile tied to the project (see `crate::trackchat`). The user's messages on the right, Claude's answers
//! (Markdown) and the tools it used on the left; what it would change waits for the user's leave (allowed:
//! the conversation goes on with it granted). As egui's (app/trackchat.rs); the conversations are shared
//! by the windows (`Shared::track.chat`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{AnyElement, Context, Entity, ExternalPaths, FontWeight, KeyDownEvent, ScrollHandle, SharedString, Subscription, Window, div, prelude::*, px};

use super::trackpage::{TrackAct, card, link, primary, quiet, text, track};
use super::{Glass, Shared, Shell, with_alpha_hsla};
use crate::i18n::Strings;
use crate::track::{Project, format_minutes as hm};
use crate::trackchat::{self, Chat, Event, Item, Running};
use crate::ui::colors::{self, hsla};
use crate::ui::noteedit::{NoteEditor, NoteEvent};

/// The conversations, shared by the windows.
pub struct ChatData {
    tx: Sender<(String, Event)>,
    rx: Receiver<(String, Event)>,
    /// The conversations read, by project.
    chats: HashMap<String, Chat>,
    running: HashMap<String, Running>,
}

impl Default for ChatData {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self { tx, rx, chats: HashMap::new(), running: HashMap::new() }
    }
}

impl ChatData {
    pub(super) fn is_running(&self, project: &str) -> bool {
        self.running.contains_key(project)
    }

    fn chat(&mut self, project: &str) -> &mut Chat {
        self.chats.entry(project.to_owned()).or_insert_with(|| Chat::load(project))
    }
}

/// The tab's parts in this window.
#[derive(Default)]
pub(super) struct ChatUi {
    /// What is being typed: its project, the editor.
    input: Option<(String, Entity<NoteEditor>, Subscription)>,
    /// What was typed, by project (the editor shows one).
    typed: HashMap<String, String>,
    /// "New conversation" clicked once (a second click forgets it).
    confirm_clear: Option<String>,
    /// The files to send with the next message (kept in the project's attachments folder), by project.
    pending: HashMap<String, Vec<PathBuf>>,
    /// A file that couldn't be kept, said under the field.
    attach_error: Option<String>,
    scroll: ScrollHandle,
    /// The messages shown last frame (more: scrolled to the bottom).
    seen: usize,
}

/// What the tab's controls ask.
#[derive(Clone)]
pub(crate) enum ChatAct {
    Send,
    Stop,
    Clear,
    Attach,
    Unattach(usize),
    AcceptEdits(bool),
    Allow(usize),
    Refuse(usize),
}

/// What the tools Claude used are said as.
fn tool_said(t: &Strings, name: &str) -> &'static str {
    match name {
        "Read" | "NotebookRead" => t.track_chat_read,
        "Write" => t.track_chat_write,
        "Edit" | "MultiEdit" | "NotebookEdit" => t.track_chat_edit,
        "Bash" => t.track_chat_run,
        "Glob" | "Grep" => t.track_chat_search,
        "WebFetch" | "WebSearch" => t.track_chat_web,
        "TodoWrite" => t.track_chat_todo,
        "Task" | "Agent" => t.track_chat_agent,
        _ => "",
    }
}

impl Shell {
    /// The folder Claude works in for a project: the first folder of the profile tied to it.
    fn track_chat_cwd(&self, project: &str) -> Option<PathBuf> {
        let profile = self.config.settings.track_profiles.get(project)?;
        let p = self.config.profiles.iter().find(|p| p.id == *profile)?;
        p.tab.layout.cwds().into_iter().flatten().find(|d| d.is_dir())
    }

    /// Collects what the conversations going on said.
    pub(super) fn track_chat_poll(&mut self, cx: &mut Context<Self>) {
        let mut touched = Vec::new();
        let chat = &mut cx.global_mut::<Shared>().track.chat;
        let mut any = false;
        while let Ok((project, event)) = chat.rx.try_recv() {
            any = true;
            let c = chat.chats.entry(project.clone()).or_insert_with(|| Chat::load(&project));
            match event {
                Event::Session(id) => c.session = Some(id),
                Event::Item(item) => c.items.push(item),
                Event::Done(error) => {
                    chat.running.remove(&project);
                    if let Some(text) = error {
                        c.items.push(Item::Error { text });
                    }
                    // Claude may have logged a task: the project read again.
                    touched.push(project.clone());
                }
            }
            if let Some(c) = chat.chats.get_mut(&project) {
                c.save(&project);
            }
        }
        for project in touched {
            self.track_refresh(cx);
            if self.config.settings.track_selected.as_deref() == Some(project.as_str()) {
                self.track_fetch(&project, false, cx);
            }
        }
        if any {
            cx.refresh_windows();
        }
    }

    /// What Claude is told about the project, besides its usual prompt.
    fn track_chat_system(&self, p: &Project, cwd: &std::path::Path) -> String {
        let ronnie = crate::claude::ronnie_command("track");
        let counters: Vec<String> = p.counters.iter().filter(|c| c.closed.is_none()).map(|c| format!("\"{}\" ({} of {} left)", c.label, hm(c.left()), hm(c.minutes as i64))).collect();
        let quotes: Vec<String> = p.quotes.iter().filter(|q| q.closed.is_none()).map(|q| format!("\"{}\"", q.title())).collect();
        let recent: Vec<String> = p.tasks.iter().take(8).map(|x| format!("{} {} {}", x.day, hm(x.minutes as i64), x.label.replace('\n', " "))).collect();
        let language = match self.config.settings.language {
            crate::i18n::Lang::En => "English",
            _ => "French",
        };
        format!(
            "You are talking with the user in the \"Suivi\" (project tracking) page of Ronnie, not in a terminal: answer in {language}, \
short, in light Markdown (paragraphs, lists, `code`, **bold**, code blocks; no tables). This conversation is about the project \
\"{name}\" (client: {client}; tracking id {id}), whose code is in {cwd}, your working folder. The user may ask you to do a task \
in it, to explain or check something, or to log time.\n\
Writing files and running commands are refused at first: the user sees in the page what you wanted to do and allows it or not; \
when allowed, you are resumed and must then do exactly that. Say briefly what you are about to change before trying.\n\
Project tracking, with `{ronnie} …` (always allowed): `{ronnie} show {id}` (counters, quotes, tasks), `{ronnie} task {id} \
<duration> <description> [--day D] [--counter [C] | --quote Q | --free | --maintenance]` (no charge given: the current \
counter; `--item I`: on a planned task; `--by NAME`: who asked for it), `{ronnie} counter {id} <hours> [label]`, `{ronnie} quote {id} <label> [--number N] [--hours H]`, \
`{ronnie} item {id} <title> --quote Q [--parent I] [--hours H] [--body MD]` (a quote's planned tasks and sub-tasks), `{ronnie} item status {id} <item> \
todo|doing|done`; descriptions in Markdown. Log a task when the user \
asks; when you have finished a piece of work, propose once to log it (a description in the user's language, an estimate of \
the time it would have taken the user, how to charge it) and log it only once they agree. A counter used up: propose a new one.\n\
Open counters: {counters}. Open quotes: {quotes}. Last tasks: {recent}.",
            name = p.name,
            client = p.client.as_deref().unwrap_or("none"),
            id = p.id,
            cwd = cwd.display(),
            counters = if counters.is_empty() { "none".into() } else { counters.join(", ") },
            quotes = if quotes.is_empty() { "none".into() } else { quotes.join(", ") },
            recent = if recent.is_empty() { "none".into() } else { recent.join("; ") },
        )
    }

    /// A message to Claude about the project (`allowed`: actions the user just allowed).
    fn track_chat_send(&mut self, p: &Project, text: String, files: Vec<PathBuf>, allowed: Vec<String>, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(cwd) = self.track_chat_cwd(&p.id) else { return };
        let system = self.track_chat_system(p, &cwd);
        let shared = cx.global_mut::<Shared>();
        let waker = shared.waker.clone();
        let data = &mut shared.track.chat;
        let tx = data.tx.clone();
        let chat = data.chat(&p.id);
        if allowed.is_empty() {
            let names = files.iter().map(|f| f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect();
            chat.items.push(Item::User { text: text.clone(), files: names });
        }
        // The files sent: their paths, for Claude to read them (images and PDFs included).
        let mut prompt = text;
        if !files.is_empty() {
            prompt.push_str(&format!("\n\n{}\n", t.track_chat_files_prompt));
            for f in &files {
                prompt.push_str(&format!("- {}\n", f.display()));
            }
        }
        let add_dirs = trackchat::attachments_dir(&p.id).filter(|d| d.is_dir()).into_iter().collect();
        let ask = trackchat::Ask { project: p.id.clone(), cwd, prompt, session: chat.session.clone(), accept_edits: chat.accept_edits, allowed, system, add_dirs };
        match trackchat::start(ask, tx, move || waker.request_repaint()) {
            Ok(running) => {
                data.running.insert(p.id.clone(), running);
            }
            Err(e) => data.chat(&p.id).items.push(Item::Error { text: format!("{} : {e}", t.track_chat_failed) }),
        }
        data.chat(&p.id).save(&p.id);
        cx.refresh_windows();
    }

    /// Files dropped or picked (or an image pasted): kept in the project's folder, sent with the next message.
    fn track_chat_keep(&mut self, id: &str, files: Vec<PathBuf>, png: Option<Vec<u8>>) {
        let Some(dir) = trackchat::attachments_dir(id) else { return };
        let Some(ui) = self.track_ui.as_mut() else { return };
        ui.chat.attach_error = None;
        let mut kept = Vec::new();
        for f in files.iter().filter(|f| f.is_file()) {
            match trackchat::keep_file(&dir, f) {
                Ok(p) => kept.push(p),
                Err(e) => ui.chat.attach_error = Some(format!("{} : {e}", f.display())),
            }
        }
        if let Some(png) = png {
            match trackchat::keep_png(&dir, &png) {
                Ok(p) => kept.push(p),
                Err(e) => ui.chat.attach_error = Some(format!("image : {e}")),
            }
        }
        ui.chat.pending.entry(id.to_owned()).or_default().extend(kept);
    }

    /// What the tab's controls asked.
    pub(super) fn track_chat_act(&mut self, act: ChatAct, cx: &mut Context<Self>) {
        let Some(p) = self.config.settings.track_selected.clone().and_then(|id| track(cx).projects.get(&id).cloned()) else { return };
        let t = self.config.settings.language.strings();
        let id = p.id.clone();
        match act {
            ChatAct::Send => {
                if track(cx).chat.is_running(&id) {
                    return;
                }
                let Some((pid, editor, _)) = self.track_ui.as_ref().and_then(|u| u.chat.input.as_ref()) else { return };
                if *pid != id {
                    return;
                }
                let editor = editor.clone();
                let text = editor.read(cx).text().trim().to_owned();
                let has_files = self.track_ui.as_ref().is_some_and(|u| u.chat.pending.get(&id).is_some_and(|f| !f.is_empty()));
                if text.is_empty() && !has_files {
                    return;
                }
                editor.update(cx, |e, cx| e.set_text("", false, cx));
                let files = self.track_ui.as_mut().map(|u| {
                    u.chat.confirm_clear = None;
                    u.chat.attach_error = None;
                    u.chat.typed.remove(&id);
                    u.chat.pending.remove(&id).unwrap_or_default()
                });
                self.track_chat_send(&p, text, files.unwrap_or_default(), Vec::new(), cx);
            }
            ChatAct::Stop => {
                let data = &mut cx.global_mut::<Shared>().track.chat;
                if let Some(r) = data.running.remove(&id) {
                    r.stop();
                    let c = data.chat(&id);
                    c.items.push(Item::Stopped);
                    c.save(&id);
                }
                cx.refresh_windows();
            }
            ChatAct::Clear => {
                let Some(ui) = self.track_ui.as_mut() else { return };
                if ui.chat.confirm_clear.as_deref() == Some(id.as_str()) {
                    ui.chat.confirm_clear = None;
                    Chat::clear(&id);
                    cx.global_mut::<Shared>().track.chat.chats.remove(&id);
                } else {
                    ui.chat.confirm_clear = Some(id);
                }
            }
            ChatAct::Attach => {
                let answer = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(paths))) = answer.await else { return };
                    let _ = this.update(cx, |this, cx| {
                        this.track_chat_keep(&id, paths, None);
                        cx.notify();
                    });
                })
                .detach();
            }
            ChatAct::Unattach(k) => {
                if let Some(files) = self.track_ui.as_mut().and_then(|u| u.chat.pending.get_mut(&id))
                    && k < files.len()
                {
                    let f = files.remove(k);
                    let _ = std::fs::remove_file(f);
                }
            }
            ChatAct::AcceptEdits(on) => {
                let c = cx.global_mut::<Shared>().track.chat.chat(&id);
                c.accept_edits = on;
                c.save(&id);
            }
            ChatAct::Allow(k) => {
                let c = cx.global_mut::<Shared>().track.chat.chat(&id);
                if let Some(Item::Ask { denials, answered }) = c.items.get_mut(k) {
                    *answered = Some(true);
                    let rules: Vec<String> = denials.iter().map(|d| d.rule.clone()).collect();
                    self.track_chat_send(&p, t.track_chat_allowed_prompt.to_owned(), Vec::new(), rules, cx);
                }
            }
            ChatAct::Refuse(k) => {
                let c = cx.global_mut::<Shared>().track.chat.chat(&id);
                if let Some(Item::Ask { answered, .. }) = c.items.get_mut(k) {
                    *answered = Some(false);
                }
                c.save(&id);
            }
        }
        cx.notify();
    }

    fn chat_on(&self, act: ChatAct, cx: &mut Context<Self>) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
            cx.stop_propagation();
            this.track_chat_act(act.clone(), cx);
        })
    }

    /// The field to write in, for project `id` (made again when the project changes).
    fn track_chat_input(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<NoteEditor> {
        let t = self.config.settings.language.strings();
        if let Some((pid, e, _)) = self.track_ui.as_ref().and_then(|u| u.chat.input.as_ref())
            && pid == id
        {
            return e.clone();
        }
        // What was typed for the other project, kept.
        if let Some(ui) = self.track_ui.as_mut()
            && let Some((pid, e, _)) = ui.chat.input.take()
        {
            ui.chat.typed.insert(pid, e.read(cx).text().to_owned());
        }
        let typed = self.track_ui.as_ref().and_then(|u| u.chat.typed.get(id).cloned()).unwrap_or_default();
        let editor = cx.new(|cx| {
            let mut e = NoteEditor::compact(cx, &typed, false, t.track_chat_hint);
            e.raw = true;
            e.min_lines = 2;
            e
        });
        let pid = id.to_owned();
        let sub = cx.subscribe_in(&editor, window, move |this: &mut Self, _, ev: &NoteEvent, _, cx| match ev {
            // An image pasted: sent with the next message (not put in the text).
            NoteEvent::Pasted(_, png) => {
                this.track_chat_keep(&pid, Vec::new(), Some(png.clone()));
                cx.notify();
            }
            _ => cx.notify(),
        });
        if let Some(ui) = self.track_ui.as_mut() {
            ui.chat.input = Some((id.to_owned(), editor.clone(), sub));
        }
        editor
    }

    /// The "Claude" tab: the conversation, then what to send.
    pub(super) fn track_chat_view(&mut self, g: &Glass, p: &Project, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let Some(cwd) = self.track_chat_cwd(&p.id) else {
            return div().flex().flex_col().gap(px(8.)).pt(px(6.)).child(text(13., g.muted, t.track_chat_no_folder)).child(div().flex().child(quiet(g, "chat-settings", &format!("⚙  {}", t.track_settings)).on_click(self.act_on(TrackAct::Edit, cx)))).into_any_element();
        };
        let id = p.id.clone();
        let input = self.track_chat_input(&id, window, cx);
        let data = &mut cx.global_mut::<Shared>().track.chat;
        let running = data.is_running(&id);
        let chat = data.chat(&id).clone();
        let accept = chat.accept_edits;
        let bubble_w = (width * 0.78).min(720.0);
        let scroll = self.track_ui.as_ref().map(|u| u.chat.scroll.clone()).unwrap_or_default();
        if let Some(ui) = self.track_ui.as_mut()
            && ui.chat.seen != chat.items.len() + usize::from(running)
        {
            ui.chat.seen = chat.items.len() + usize::from(running);
            scroll.scroll_to_bottom();
        }
        let mut list = div().id(SharedString::from(format!("chat-{id}"))).flex_1().min_h_0().overflow_y_scroll().track_scroll(&scroll).flex().flex_col().pr(px(14.));
        if chat.items.is_empty() {
            list = list.child(text(12.5, g.muted, t.track_chat_intro.replace("{dir}", &cwd.display().to_string())).mt(px(8.)));
        }
        let orange = hsla(super::trackpage::ORANGE);
        for (k, item) in chat.items.iter().enumerate() {
            list = list.child(match item {
                Item::User { text: said, files } => div()
                    .mt(px(8.))
                    .flex()
                    .justify_end()
                    .child(div().max_w(px(bubble_w)).px(px(12.)).py(px(8.)).rounded(px(10.)).bg(with_alpha_hsla(g.accent, 0.22)).flex().flex_col().items_end().when(!said.is_empty(), |d| d.child(text(13., g.text, said.clone()))).children(files.iter().map(|f| text(11.5, g.muted, format!("📎 {f}")))))
                    .into_any_element(),
                Item::Claude { text: said } => {
                    let view = self.md_view(format!("chat:{id}:{k}"), said, false, window, cx);
                    div().mt(px(8.)).child(card(g).max_w(px(bubble_w)).px(px(12.)).py(px(6.)).child(view)).into_any_element()
                }
                Item::Tool { name, detail } => {
                    let verb = tool_said(t, name);
                    let line = match (verb.is_empty(), detail.is_empty()) {
                        (true, _) => format!("·  {name} {detail}"),
                        (false, true) => format!("·  {verb}"),
                        (false, false) => format!("·  {verb} {detail}"),
                    };
                    super::trackpage::line(11.5, with_alpha_hsla(g.muted, 0.75), line).mt(px(2.)).font_family(crate::ui::pane::mono_font()).into_any_element()
                }
                Item::Ask { denials, answered } => {
                    let mut b = div().mt(px(8.)).max_w(px(bubble_w)).p(px(12.)).rounded(px(10.)).bg(with_alpha_hsla(orange, 0.12)).border_1().border_color(with_alpha_hsla(orange, 0.6)).flex().flex_col().gap(px(2.)).child(text(12.5, g.text, t.track_chat_ask).font_weight(FontWeight::BOLD));
                    for d in denials {
                        let verb = tool_said(t, &d.tool);
                        let verb = if verb.is_empty() { d.tool.as_str() } else { verb };
                        b = b.child(text(12., g.text, format!("•  {verb}  {}", d.detail)).font_family(crate::ui::pane::mono_font()));
                    }
                    b = b.child(match answered {
                        None if !running => div().mt(px(6.)).flex().gap(px(8.)).child(primary(g, ("chat-allow", k), t.track_chat_allow).on_click(self.chat_on(ChatAct::Allow(k), cx))).child(quiet(g, ("chat-refuse", k), t.track_chat_refuse).on_click(self.chat_on(ChatAct::Refuse(k), cx))),
                        None => div(),
                        Some(true) => text(11.5, g.muted, t.track_chat_allowed).mt(px(6.)),
                        Some(false) => text(11.5, g.muted, t.track_chat_refused).mt(px(6.)),
                    });
                    b.into_any_element()
                }
                Item::Error { text: said } => text(12., colors::danger(), said.clone()).mt(px(6.)).into_any_element(),
                Item::Stopped => text(11.5, g.muted, t.track_chat_stopped).mt(px(4.)).into_any_element(),
            });
        }
        if running {
            list = list.child(text(12., g.muted, format!("⏳  {}", t.track_chat_working)).mt(px(8.)));
        }
        list = list.child(div().h(px(6.)));

        // What to send: Return sends, Shift Return goes to the line.
        let pending = self.track_ui.as_ref().and_then(|u| u.chat.pending.get(&id).cloned()).unwrap_or_default();
        let attach_error = self.track_ui.as_ref().and_then(|u| u.chat.attach_error.clone());
        let ready = !input.read(cx).text().trim().is_empty() || !pending.is_empty();
        let focused = input.read(cx).focus.is_focused(window);
        let mut bottom = div().flex_none().flex().flex_col().gap(px(4.)).pt(px(6.));
        if !pending.is_empty() {
            bottom = bottom.child(div().flex().flex_wrap().gap(px(4.)).children(pending.iter().enumerate().map(|(k, f)| {
                let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                div().flex().items_center().gap(px(4.)).pl(px(8.)).pr(px(2.)).py(px(2.)).rounded(px(6.)).bg(g.hover).child(text(11.5, g.text, format!("📎 {name}"))).child(link(("chat-unattach", k), "✕", g.muted).text_size(px(10.)).tooltip(super::tree::tooltip(t.track_chat_unattach)).on_click(self.chat_on(ChatAct::Unattach(k), cx)))
            })));
        }
        if let Some(e) = attach_error {
            bottom = bottom.child(text(11.5, colors::danger(), e));
        }
        let send = if running {
            quiet(g, "chat-stop", &format!("■  {}", t.track_chat_stop)).w(px(100.)).justify_center().on_click(self.chat_on(ChatAct::Stop, cx)).into_any_element()
        } else {
            primary(g, "chat-send", t.track_chat_send).w(px(100.)).justify_center().when(!ready, |d| d.opacity(0.5)).on_click(self.chat_on(ChatAct::Send, cx)).into_any_element()
        };
        bottom = bottom.child(
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .child(super::dbpage::icon_button(g, "chat-attach", "paperclip", t.track_chat_attach).size(px(30.)).on_click(self.chat_on(ChatAct::Attach, cx)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(if focused { g.accent } else { g.edge })
                        .bg(g.hover)
                        .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                            let k = &ev.keystroke;
                            if k.key == "enter" && !k.modifiers.shift && !k.modifiers.platform && !k.modifiers.control && !k.modifiers.alt {
                                cx.stop_propagation();
                                this.track_chat_act(ChatAct::Send, cx);
                            }
                        }))
                        .child(input),
                )
                .child(send),
        );
        let confirming = self.track_ui.as_ref().is_some_and(|u| u.chat.confirm_clear.as_deref() == Some(id.as_str()));
        bottom = bottom.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().id("chat-accept").flex().items_center().gap(px(6.)).when(!running, |d| d.cursor_pointer().on_click(self.chat_on(ChatAct::AcceptEdits(!accept), cx))).when(running, |d| d.opacity(0.5)).child(super::dbpage::checkbox(g, accept, false)).child(text(11.5, g.muted, t.track_chat_accept_edits)))
                .child(super::trackpage::line(11., with_alpha_hsla(g.muted, 0.7), format!("·  {}", cwd.display())).flex_1().min_w_0())
                .when(!chat.items.is_empty() && !running, |d| d.child(link("chat-clear", if confirming { t.track_chat_clear_sure } else { t.track_chat_clear }, g.muted).text_size(px(11.5)).on_click(self.chat_on(ChatAct::Clear, cx)))),
        );
        // Files dropped on the tab: sent with the next message.
        div()
            .id("chat-tab")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .drag_over::<ExternalPaths>({
                let accent = g.accent;
                move |s, _, _, _| s.border_2().border_color(accent).rounded(px(12.))
            })
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                let Some(id) = this.config.settings.track_selected.clone() else { return };
                this.track_chat_keep(&id, paths.paths().to_vec(), None);
                cx.notify();
            }))
            .child(list)
            .child(bottom)
            .into_any_element()
    }
}
