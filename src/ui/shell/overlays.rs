//! What opens over the panes: the search of a pane (its output, or the commands typed in it) and
//! the questions asked before acting (pasting several lines, opening a link that isn't a web page).

use gpui::{BoxShadow, ClickEvent, Context, Entity, FontWeight, InteractiveElement, ParentElement, Styled, Subscription, Window, div, point, prelude::*, px};

use super::{Shell, glass_panel, with_alpha_hsla};
use crate::pane::PaneId;
use crate::ui::Look;
use crate::ui::field::{Field, FieldEvent};

/// A pane's search box.
pub(super) struct Search {
    tab: usize,
    pane: PaneId,
    /// The output (true) or the commands typed (false).
    text: bool,
    local: bool,
    field: Entity<Field>,
    entries: Vec<String>,
    lower: Vec<String>,
    selected: usize,
    status: (usize, usize),
    _sub: Subscription,
}

impl Search {
    fn matches(&self, query: &str) -> Vec<&str> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        self.entries.iter().zip(&self.lower).filter(|(_, lower)| words.iter().all(|w| lower.contains(w))).map(|(e, _)| e.as_str()).take(200).collect()
    }
}

/// A question before acting.
pub(super) enum Confirm {
    Paste { tab: usize, pane: PaneId, text: String },
    Link(String),
    Close { what: super::closing::Closing, busy: Vec<String>, dont_ask: bool },
    /// "Are you sure, warrior?": Enter held back on a destructive command (see `crate::guard`).
    Guard { tab: usize, pane: PaneId, line: String, danger: crate::guard::Danger },
    /// Files of the tree to delete.
    DeleteFiles(Vec<std::path::PathBuf>),
    /// An SSH server to restart: the command typed in its pane.
    Reboot { tab: usize, pane: PaneId, host: String, command: String },
}

/// The sign of the horns, as the metal guard shows it.
fn metal_hand() -> std::sync::Arc<gpui::Image> {
    thread_local! {
        static HAND: std::sync::Arc<gpui::Image> = std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, include_bytes!("../../../assets/icon/metal-hand.png").to_vec()));
    }
    HAND.with(std::sync::Arc::clone)
}

impl Shell {
    /// Opens the search of the focused pane, or switches its mode, or closes it when it's already
    /// in that mode.
    pub(super) fn open_search(&mut self, text: bool, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        let Some(tab) = self.tabs.get_mut(index) else { return };
        let pane = tab.focused;
        if let Some(search) = self.search.as_mut().filter(|s| s.tab == index && s.pane == pane) {
            if search.text == text {
                self.close_search(window, cx);
            } else {
                search.text = text || !search.local;
                let field = search.field.clone();
                let query = field.read(cx).text().to_owned();
                self.search_changed(&query, cx);
                window.focus(&field.read(cx).focus.clone());
            }
            cx.notify();
            return;
        }
        self.close_search(window, cx);
        let Some(tab) = self.tabs.get_mut(index) else { return };
        let local = tab.ssh.is_none();
        let history = *tab.histories.entry(pane).or_insert_with(uuid::Uuid::new_v4);
        let entries = if local { crate::shell::history_path(history).map(|p| crate::shell::read_history(&p)).unwrap_or_default() } else { Vec::new() };
        let lower = entries.iter().map(|e| e.to_lowercase()).collect();
        let t = self.config.settings.language.strings();
        let field = cx.new(|cx| Field::new(format!("🔍  {}", t.search_text_hint), cx));
        let sub = cx.subscribe_in(&field, window, |this, field, ev: &FieldEvent, window, cx| {
            let query = field.read(cx).text().to_owned();
            this.search_event(ev, &query, window, cx);
        });
        window.focus(&field.read(cx).focus.clone());
        self.search = Some(Search { tab: index, pane, text: text || !local, local, field, entries, lower, selected: 0, status: (0, 0), _sub: sub });
        cx.notify();
    }

    pub(super) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(search) = self.search.take() {
            if let Some(p) = self.tabs.get(search.tab).and_then(|t| t.panes.get(&search.pane)) {
                p.update(cx, |p, _| p.term.clear_find());
            }
            self.focus_pane(window, cx);
            cx.notify();
        }
    }

    fn pane_of(&self, tab: usize, pane: PaneId) -> Option<Entity<crate::ui::pane::TermPane>> {
        self.tabs.get(tab).and_then(|t| t.panes.get(&pane)).cloned()
    }

    fn search_changed(&mut self, query: &str, cx: &mut Context<Self>) {
        let Some(search) = self.search.as_mut() else { return };
        search.selected = 0;
        let (tab, id, text) = (search.tab, search.pane, search.text);
        let Some(pane) = self.pane_of(tab, id) else { return };
        let status = pane.update(cx, |p, cx| {
            cx.notify();
            if !text || query.is_empty() {
                p.term.clear_find();
                (0, 0)
            } else {
                p.term.find(query)
            }
        });
        if let Some(search) = self.search.as_mut() {
            search.status = status;
        }
    }

    fn search_step(&mut self, older: bool, cx: &mut Context<Self>) {
        let Some(search) = self.search.as_ref() else { return };
        let Some(pane) = self.pane_of(search.tab, search.pane) else { return };
        let status = pane.update(cx, |p, cx| {
            cx.notify();
            p.term.find_step(older);
            p.term.find_status()
        });
        if let Some(search) = self.search.as_mut() {
            search.status = status;
        }
    }

    /// A command of the history chosen: typed at the prompt, run with ⌘ (Ctrl elsewhere).
    fn search_pick(&mut self, command: String, run: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = self.search.as_ref() else { return };
        if let Some(pane) = self.pane_of(search.tab, search.pane) {
            pane.update(cx, |p, _| {
                p.term.paste_text(&command);
                if run {
                    p.term.type_text("\r");
                }
            });
        }
        self.close_search(window, cx);
    }

    fn search_event(&mut self, ev: &FieldEvent, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = self.search.as_mut() else { return };
        let text = search.text;
        match ev {
            FieldEvent::Tab => {}
            FieldEvent::Changed => self.search_changed(query, cx),
            FieldEvent::Cancel => self.close_search(window, cx),
            FieldEvent::Up if text => self.search_step(true, cx),
            FieldEvent::Down if text => self.search_step(false, cx),
            FieldEvent::Submit { shift, .. } if text => self.search_step(!shift, cx),
            FieldEvent::Up => search.selected = search.selected.saturating_sub(1),
            FieldEvent::Down => {
                let n = search.matches(query).len();
                search.selected = (search.selected + 1).min(n.saturating_sub(1));
            }
            FieldEvent::Submit { command, .. } => {
                if let Some(c) = search.matches(query).get(search.selected).map(|c| c.to_string()) {
                    self.search_pick(c, *command, window, cx);
                }
            }
        }
        cx.notify();
    }

    /// The search box, over the top of its pane.
    pub(super) fn search_box(&self, pane: PaneId, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let search = self.search.as_ref().filter(|s| s.tab == self.active && s.pane == pane)?;
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let s = &self.config.settings.shortcuts;
        let query = search.field.read(cx).text().to_owned();
        let mode = |id: &'static str, label: String, on: bool, text: bool| {
            div()
                .id(id)
                .px(px(12.))
                .py(px(5.))
                .rounded_full()
                .text_size(px(12.))
                .cursor_pointer()
                .when(on, |d| d.bg(g.accent).text_color(g.on_accent))
                .when(!on, |d| d.hover(|s| s.bg(g.hover)))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.open_search(text, window, cx)))
                .child(label)
        };
        let mut modes = div().flex().gap(px(4.)).child(mode("s-text", format!("{}  {}", t.search_text, s.find_text.label()), search.text, true));
        if search.local {
            modes = modes.child(mode("s-cmd", format!("{}  {}", t.search_commands, s.find_commands.label()), !search.text, false));
        }
        let field = div().px(px(12.)).py(px(8.)).rounded(px(12.)).bg(g.hover).border_1().border_color(g.edge).font_family(crate::ui::pane::mono_font()).text_size(px(13.)).child(search.field.clone());
        let mut panel = glass_panel(&g)
            .id("search")
            .absolute()
            .top(px(super::PANE_HEAD + 8.))
            .left(px(16.))
            .right(px(16.))
            .max_w(px(620.))
            .mx_auto()
            .p(px(12.))
            .rounded(px(18.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .bg(with_alpha_hsla(g.panel, 0.96))
            .border_color(with_alpha_hsla(g.accent, 0.6))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(modes)
            .child(field);
        if search.text {
            let (current, total) = search.status;
            let status = if query.is_empty() {
                String::new()
            } else if total == 0 {
                t.search_none.to_owned()
            } else {
                format!("{current} / {total}")
            };
            let arrow = |id: &'static str, glyph: &'static str, older: bool| {
                let tip: gpui::SharedString = if older { t.search_older } else { t.search_newer }.into();
                div().id(id).px(px(10.)).py(px(2.)).rounded(px(8.)).cursor_pointer().hover(|s| s.bg(g.hover)).tooltip(move |_, cx| cx.new(|_| super::panebar::Tip(tip.clone())).into()).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.search_step(older, cx))).child(glyph)
            };
            panel = panel
                .child(div().flex().items_center().text_size(px(12.5)).text_color(g.muted).child(div().flex_1().child(status)).child(arrow("s-up", "↑", true)).child(arrow("s-down", "↓", false)))
                .child(div().text_size(px(11.)).text_color(g.muted).child(t.search_text_keys));
        } else {
            let matches = search.matches(&query);
            let rows = matches.iter().enumerate().map(|(i, command)| {
                let picked = i == search.selected;
                let command = command.to_string();
                div()
                    .id(("s-row", i))
                    .px(px(10.))
                    .py(px(4.))
                    .rounded(px(8.))
                    .font_family(crate::ui::pane::mono_font())
                    .text_size(px(12.5))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .cursor_pointer()
                    .text_color(if picked { g.text } else { g.muted })
                    .when(picked, |d| d.bg(g.picked))
                    .hover(|s| s.bg(g.hover))
                    .child(command.replace('\n', " ⏎ "))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.search_pick(command.clone(), false, window, cx)))
            });
            panel = panel
                .when(matches.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(g.muted).child(t.history_empty)))
                .child(div().id("s-list").flex().flex_col().max_h(px(300.)).overflow_y_scroll().children(rows))
                .child(div().text_size(px(11.)).text_color(g.muted).child(t.history_search_hint));
        }
        Some(panel)
    }

    /// The question waiting: a paste of several lines, a link to open.
    pub(super) fn take_confirm(&mut self, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            return;
        }
        let index = self.active;
        let Some(tab) = self.tabs.get(index) else { return };
        for (id, pane) in &tab.panes {
            let (paste, link) = pane.update(cx, |p, _| (p.term.take_pending_paste(), p.term.take_link_request()));
            if let Some(text) = paste {
                self.confirm = Some(Confirm::Paste { tab: index, pane: *id, text });
                return;
            }
            if let Some(url) = link {
                self.confirm = Some(Confirm::Link(url));
                return;
            }
        }
    }

    pub(super) fn answer(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.confirm.take() {
            Some(Confirm::Paste { tab, pane, text }) if yes => {
                if let Some(p) = self.pane_of(tab, pane) {
                    p.update(cx, |p, _| p.term.paste_confirmed(&text));
                }
            }
            Some(Confirm::Link(url)) if yes => crate::terminal::open_url(&url),
            // Run anyway: the Enter held back; else the line stays typed, to fix it.
            Some(Confirm::Guard { tab, pane, .. }) if yes => {
                if let Some(p) = self.pane_of(tab, pane) {
                    p.update(cx, |p, _| p.term.type_text("\r"));
                }
            }
            Some(Confirm::DeleteFiles(paths)) if yes => self.delete_files(&paths),
            // The line typed so far cleared first (Ctrl+U).
            Some(Confirm::Reboot { tab, pane, command, .. }) if yes => {
                if let Some(p) = self.pane_of(tab, pane) {
                    p.update(cx, |p, _| p.term.type_text(&format!("\x15{command}\r")));
                }
            }
            Some(Confirm::Close { what, dont_ask, .. }) if yes => {
                if dont_ask {
                    self.config.settings.confirm_close_busy = false;
                }
                self.do_close(what, window, cx);
            }
            _ => {}
        }
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// The question, in the middle of the window over a veil.
    pub(super) fn confirm_box(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let confirm = self.confirm.as_ref()?;
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let (title, body, detail, ok) = match confirm {
            Confirm::Paste { text, .. } => {
                let lines: Vec<&str> = text.lines().collect();
                let mut shown: Vec<String> = lines.iter().take(8).map(|l| l.to_string()).collect();
                if lines.len() > 8 {
                    shown.push(format!("…  +{}", lines.len() - 8));
                }
                (t.paste_title.replace("{n}", &lines.len().to_string()), t.paste_body, shown, t.paste_confirm)
            }
            Confirm::Link(url) => (t.open_link_title.to_owned(), t.open_link_body, vec![url.clone()], t.open_link),
            Confirm::Guard { line, .. } => (t.guard_title.to_owned(), "", vec![line.clone()], t.guard_run),
            Confirm::Reboot { host, command, .. } => (t.reboot_title.replace("{host}", host), t.reboot_body, vec![command.clone()], t.reboot_confirm),
            Confirm::DeleteFiles(paths) => {
                let mut shown: Vec<String> = paths.iter().take(8).map(|p| format!("•  {}", p.display())).collect();
                if paths.len() > 8 {
                    shown.push(format!("…  +{}", paths.len() - 8));
                }
                (t.files_delete_title.replace("{n}", &paths.len().to_string()), t.files_delete_body, shown, t.delete)
            }
            Confirm::Close { busy, .. } => {
                let mut shown: Vec<String> = busy.iter().take(8).map(|b| format!("•  {b}")).collect();
                if busy.len() > 8 {
                    shown.push(format!("…  +{}", busy.len() - 8));
                }
                let (title, body) = match confirm {
                    Confirm::Close { what: super::closing::Closing::All(true), .. } => (t.close_all_ssh_title, t.close_all_body),
                    Confirm::Close { what: super::closing::Closing::All(false), .. } => (t.close_all_terminals_title, t.close_all_body),
                    _ => (t.close_anyway_title, t.close_anyway_body),
                };
                (title.to_owned(), body, shown, t.close)
            }
        };
        // A tab or a pane only: quitting always asks.
        let dont_ask = match confirm {
            Confirm::Close { what: super::closing::Closing::Pane(..) | super::closing::Closing::Tab(_), dont_ask, .. } => Some(*dont_ask),
            _ => None,
        };
        let closing = matches!(confirm, Confirm::Close { .. } | Confirm::Guard { .. } | Confirm::DeleteFiles(_) | Confirm::Reboot { .. });
        let guard = match confirm {
            Confirm::Guard { danger, .. } => Some(danger.reason(t)),
            _ => None,
        };
        let button = |id: &'static str, label: &'static str, yes: bool| {
            let b = div().id(id).px(px(18.)).py(px(8.)).rounded_full().cursor_pointer().font_weight(FontWeight::SEMIBOLD).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.answer(yes, window, cx))).child(label);
            if yes && closing {
                b.bg(crate::ui::colors::danger()).text_color(gpui::white())
            } else if yes {
                b.bg(g.accent).text_color(g.on_accent)
            } else {
                b.bg(g.hover).border_1().border_color(g.edge).hover(|s| s.bg(g.picked))
            }
        };
        Some(
            div()
                .id("veil")
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(gpui::hsla(0., 0., 0., 0.35))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| this.answer(false, window, cx)))
                .child(
                    glass_panel(&g)
                        .id("confirm")
                        .w(px(480.))
                        .p(px(22.))
                        .rounded(px(24.))
                        .bg(with_alpha_hsla(g.panel, 0.97))
                        .shadow(vec![BoxShadow { color: gpui::hsla(0., 0., 0., 0.45), offset: point(px(0.), px(24.)), blur_radius: px(60.), spread_radius: px(0.) }])
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .when(guard.is_some(), |d| d.border_color(crate::ui::colors::danger()).border_2())
                        .child(match guard {
                            // The metal hand, in red, beside the question.
                            Some(_) => div()
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .child(gpui::img(metal_hand()).size(px(34.)).flex_none())
                                .child(div().text_size(px(19.)).font_weight(FontWeight::BOLD).text_color(crate::ui::colors::danger()).child(title)),
                            None => div().text_size(px(17.)).font_weight(FontWeight::BOLD).child(title),
                        })
                        .when(!body.is_empty(), |d| d.child(div().text_size(px(13.5)).text_color(g.muted).child(body)))
                        .child(match &guard {
                            // The line, whole.
                            Some(_) => div().p(px(10.)).rounded(px(12.)).bg(g.hover).font_family(crate::ui::pane::mono_font()).text_size(px(13.)).children(detail.into_iter().map(|l| div().child(l))),
                            None => div().p(px(10.)).rounded(px(12.)).bg(g.hover).flex().flex_col().font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).children(detail.into_iter().map(|l| div().whitespace_nowrap().overflow_hidden().text_ellipsis().child(l))),
                        })
                        .when_some(guard.clone(), |d, reason| d.child(div().text_size(px(13.5)).child(reason)))
                        .when_some(dont_ask, |d, on| {
                            d.child(
                                div()
                                    .id("c-dont-ask")
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .cursor_pointer()
                                    .text_size(px(13.))
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        if let Some(Confirm::Close { dont_ask, .. }) = this.confirm.as_mut() {
                                            *dont_ask = !*dont_ask;
                                        }
                                        cx.notify();
                                    }))
                                    .child(div().size(px(16.)).rounded(px(5.)).border_1().border_color(g.edge).when(on, |d| d.bg(g.accent).text_color(g.on_accent).flex().items_center().justify_center().text_size(px(11.)).child("✓")))
                                    .child(t.close_dont_ask),
                            )
                        })
                        .child(div().flex().justify_end().gap(px(8.)).pt(px(6.)).child(button("c-no", t.cancel, false)).child(button("c-yes", ok, true))),
                ),
        )
    }

    /// The terminals' text `step` points bigger (negative: smaller); 0: back to the default size.
    pub(super) fn text_by(&mut self, step: f32, cx: &mut Context<Self>) {
        let size = if step == 0.0 { crate::config::default_font_size() } else { self.config.settings.font_size + step };
        self.config.settings.font_size = size.clamp(*crate::config::FONT_SIZES.start(), *crate::config::FONT_SIZES.end());
        let size = self.config.settings.font_size;
        cx.update_global::<Look, _>(|look, _| look.font_size = size);
        cx.refresh_windows();
    }
}
