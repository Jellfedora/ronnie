//! The Claude button of a local pane's bar: Claude Code started or, when it held conversations in
//! that folder already (or several accounts are on this computer), the list of them, to take one up
//! again or start a new one. In the pane when its shell waits at its prompt or Claude Code runs there
//! (the pane is started again), else (another program runs there) in a new pane beside it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AnyElement, BoxShadow, ClickEvent, Context, Entity, FontWeight, Image, ImageFormat, Pixels, Point, SharedString, Subscription, Window, div, img, point, prelude::*, px};

use super::{Shell, glass_panel, with_alpha_hsla};
use crate::claude::Session;
use crate::pane::{Direction, PaneId};
use crate::ui::Look;
use crate::ui::colors;
use crate::ui::field::{Field, FieldEvent};

pub(super) struct ClaudeList {
    pane: PaneId,
    at: Point<Pixels>,
    /// Where the conversations are kept: None, this machine's Claude Code, then its other accounts'
    /// folders (`~/.claude-pro`).
    roots: Vec<Option<PathBuf>>,
    /// Several accounts here: each conversation shows its own, and each can start a new one.
    accounts: bool,
    dir: PathBuf,
    /// Read in the background as the list opens.
    sessions: Option<Vec<Session>>,
    filter: Entity<Field>,
    /// The conversation being renamed, and its field.
    renaming: Option<(String, Entity<Field>, Subscription)>,
    /// The conversation whose deletion is to be confirmed.
    deleting: Option<String>,
    /// Why renaming or deleting failed.
    error: Option<String>,
    _sub: Subscription,
}

/// Claude's mark, decoded once.
fn mark() -> Arc<Image> {
    thread_local! {
        static MARK: Arc<Image> = Arc::new(Image::from_bytes(ImageFormat::Png, include_bytes!("../../../assets/icon/claude-logo.png").to_vec()));
    }
    MARK.with(Arc::clone)
}

/// GitHub's mark, `size` wide.
pub(super) fn github_mark(size: f32) -> impl IntoElement {
    thread_local! {
        static MARK: Arc<Image> = Arc::new(Image::from_bytes(ImageFormat::Png, include_bytes!("../../../assets/icon/github-mark.png").to_vec()));
    }
    img(MARK.with(Arc::clone)).size(px(size)).flex_none()
}

/// GitLab's logo (its tanuki, in its colors), `size` wide. Its file has red and blue swapped: GPUI turns
/// PNGs from RGBA into the BGRA it draws, but not SVGs (`Image::to_image_data`), so they come out swapped.
pub(super) fn gitlab_mark(size: f32) -> impl IntoElement {
    thread_local! {
        static MARK: Arc<Image> = Arc::new(Image::from_bytes(ImageFormat::Svg, include_bytes!("../../../assets/icon/gitlab-logo.svg").to_vec()));
    }
    img(MARK.with(Arc::clone)).size(px(size)).flex_none()
}

/// The mark, `size` wide.
pub(crate) fn claude_mark(size: f32) -> impl IntoElement {
    img(mark()).size(px(size)).flex_none()
}

/// Where the usage badge leads.
const CLAUDE_URL: &str = "https://claude.ai/";

impl Shell {
    /// The plans' usage read again, every five seconds while shown over the panes.
    pub(super) fn read_usages(&mut self) {
        if !self.config.settings.claude_usage || self.usages_read.is_some_and(|at| at.elapsed() < Duration::from_secs(5)) {
            return;
        }
        self.usages_read = Some(Instant::now());
        // Usage told more than a week ago says nothing any more.
        let now = crate::claude::now();
        self.usages = crate::claude::read_usages().into_iter().filter(|(_, u)| now - u.updated < 7 * 24 * 3600).collect();
    }

    /// The badge of Claude's plan usage in the bar of a pane where Claude Code runs (`token`: the
    /// pane's, telling which account): hovered, the details; clicked, claude.ai.
    pub(super) fn usage_badge(&self, id: PaneId, token: Option<&str>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let u = crate::claude::usage_for_pane(&self.usages, token)?;
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let now = crate::claude::now();
        let worst = [u.five_hour, u.seven_day].iter().flatten().map(|w| w.used_now(now)).fold(0.0, f32::max);
        let color = if worst >= 95.0 { colors::danger() } else if worst >= 80.0 { gpui::yellow() } else { g.accent };
        let when = |at: i64| {
            let at = chrono::DateTime::from_timestamp(at, 0).map(|d| d.with_timezone(&chrono::Local));
            let Some(at) = at else { return String::new() };
            let time = at.format("%H:%M").to_string();
            if at.date_naive() == chrono::Local::now().date_naive() { t.claude_at.replace("{t}", &time) } else { t.claude_on.replace("{d}", &at.format(t.claude_date).to_string()).replace("{t}", &time) }
        };
        let mut tip = vec![t.claude_usage_title.to_owned()];
        if let Some(w) = u.five_hour {
            tip.push(t.claude_session.replace("{p}", &format!("{:.0}", w.used_now(now))).replace("{when}", &when(w.resets_at)));
        }
        if let Some(w) = u.seven_day {
            tip.push(t.claude_week.replace("{p}", &format!("{:.0}", w.used_now(now))).replace("{when}", &when(w.resets_at)));
        }
        tip.push(t.claude_updated.replace("{n}", &((now - u.updated).max(0) / 60).to_string()));
        tip.push(t.claude_open.to_owned());
        let tip = SharedString::from(tip.join("\n"));
        Some(
            div()
                .id(("b-usage", id as usize))
                .flex_none()
                .px(px(8.))
                .py(px(2.))
                .rounded(px(7.))
                .border_1()
                .border_color(with_alpha_hsla(color, 0.5))
                .bg(g.hover)
                .text_color(color)
                .font_family(crate::ui::pane::mono_font())
                .text_size(px(12.))
                .cursor_pointer()
                .hover(|s| s.bg(g.picked))
                .tooltip(move |_, cx| cx.new(|_| super::panebar::Tip(tip.clone())).into())
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, _| crate::terminal::open_url(CLAUDE_URL))
                .whitespace_nowrap()
                .child(crate::claude::usage_text_fixed(u, now))
                .into_any_element(),
        )
    }

    /// The Claude Code account running in pane `id` ("Perso", "Pro"…, each its color), when this
    /// computer has several: the one its status line told from the pane, else the one Ronnie started.
    pub(super) fn account_badge(&self, id: PaneId, token: Option<&str>, _cx: &mut Context<Self>) -> Option<AnyElement> {
        if !crate::claude::several_accounts() {
            return None;
        }
        let t = self.config.settings.language.strings();
        let account = crate::claude::account_for_pane(&self.usages, token).or_else(|| self.claude_roots.get(&id).cloned()).unwrap_or(None);
        let (label, color): (String, gpui::Hsla) = match account.as_deref() {
            None => (t.claude_account_main.to_owned(), gpui::rgb(0x5b9cf5).into()),
            Some(name) => {
                let short = name.trim_start_matches("claude").trim_start_matches(['-', '_', '.']);
                let short = if short.is_empty() { name } else { short };
                let mut chars = short.chars();
                let label = chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default();
                (label, gpui::rgb(0xf59e0b).into())
            }
        };
        let tip = SharedString::from(t.claude_account_tip.replace("{a}", &label));
        Some(
            div()
                .id(("b-account", id as usize))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(5.))
                .px(px(7.))
                .py(px(2.))
                .rounded(px(7.))
                .border_1()
                .border_color(with_alpha_hsla(color, 0.55))
                .bg(with_alpha_hsla(color, 0.16))
                .text_color(color)
                .text_size(px(11.5))
                .font_weight(gpui::FontWeight::BOLD)
                .whitespace_nowrap()
                .tooltip(move |_, cx| cx.new(|_| super::panebar::Tip(tip.clone())).into())
                .child(claude_mark(11.))
                .child(label)
                .into_any_element(),
        )
    }

    /// The Claude button of pane `id` clicked (at `at`): Claude Code started, or the list of its
    /// conversations opened.
    pub(super) fn claude_button(&mut self, id: PaneId, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.claude_list.take().is_some_and(|l| l.pane == id) {
            cx.notify();
            return;
        }
        let Some(pane) = self.tabs.get(self.active).and_then(|t| t.panes.get(&id)).cloned() else { return };
        let Some(dir) = pane.read(cx).term.cwd() else { return };
        let roots = crate::claude::local_roots();
        if roots.len() <= 1 && !roots.iter().any(|r| crate::claude::has_sessions(r.as_deref(), &dir)) {
            self.launch_claude(id, None, None, window, cx);
            return;
        }
        self.open_claude_list(id, at, roots, dir, window, cx);
    }

    /// The list of the conversations held in `roots` for folder `dir`, under pane `id`'s button.
    pub(super) fn open_claude_list(&mut self, id: PaneId, at: Point<Pixels>, roots: Vec<Option<PathBuf>>, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let filter = cx.new(|cx| Field::new(t.claude_history_search, cx));
        let sub = cx.subscribe_in(&filter, window, |this, _, ev: &FieldEvent, window, cx| {
            match ev {
                FieldEvent::Submit { .. } => {
                    let first = this.claude_list.as_ref().and_then(|l| l.shown(cx).first().map(|s| (s.id.clone(), s.root.clone())));
                    if let (Some((id, root)), Some(pane)) = (first, this.claude_list.as_ref().map(|l| l.pane)) {
                        this.claude_list = None;
                        this.launch_claude(pane, Some(id), root, window, cx);
                    }
                }
                FieldEvent::Cancel => {
                    this.claude_list = None;
                    this.focus_pane(window, cx);
                }
                _ => {}
            }
            cx.notify();
        });
        window.focus(&filter.read(cx).focus.clone());
        let accounts = roots.len() > 1;
        let (kept, folder) = (roots.clone(), dir.clone());
        let read = cx.background_executor().spawn(async move {
            let mut list: Vec<Session> = kept.iter().flat_map(|root| crate::claude::sessions(root.as_deref(), &folder)).collect();
            // The latest first; a conversation copied into another account's folder, once: where it
            // went on last.
            list.sort_by_key(|s| std::cmp::Reverse(s.modified));
            let mut seen = std::collections::HashSet::new();
            list.retain(|s| seen.insert(s.id.clone()));
            list
        });
        cx.spawn(async move |this, cx| {
            let list = read.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(l) = this.claude_list.as_mut().filter(|l| l.pane == id) {
                    l.sessions = Some(list);
                }
                cx.notify();
            });
        })
        .detach();
        self.claude_list = Some(ClaudeList { pane: id, at, roots, accounts, dir, sessions: None, filter, renaming: None, deleting: None, error: None, _sub: sub });
        cx.notify();
    }

    /// Claude Code in pane `id`, taking up conversation `session` (in account `root`).
    fn launch_claude(&mut self, id: PaneId, session: Option<String>, root: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        // An SSH pane: Claude Code on the server, its conversations kept here.
        if self.tabs.get(self.active).is_some_and(|t| t.ssh.is_some()) {
            self.ssh_claude_launch(id, session, window, cx);
            return;
        }
        let command = crate::claude::launch_command(session.as_deref(), root.as_deref());
        self.claude_roots.insert(id, root.as_deref().map(crate::claude::account_label));
        let index = self.active;
        let Some(pane) = self.tabs.get(index).and_then(|t| t.panes.get(&id)).cloned() else { return };
        let (ready, running) = pane.update(cx, |p, _| (p.term.ready_for_commands(Duration::ZERO, true), p.term.live_program().is_some_and(crate::claude::is_claude)));
        if ready {
            // What was typed at the prompt is cleared first.
            let clear = if cfg!(windows) { "\x1b" } else { "\x05\x15" };
            pane.update(cx, |p, _| p.term.type_text(&format!("{clear}{command}")));
            self.focus_pane(window, cx);
        } else if running {
            // Claude Code there: it gives way, the pane started again.
            self.relaunch(index, id, false, cx);
            self.claude_typing.push((id, command, Instant::now()));
            self.focus_pane(window, cx);
        } else if let Some(new) = self.split_in(index, id, Direction::Right, cx) {
            // Another program: left running, Claude Code in a new pane beside it.
            self.claude_typing.push((new, command, Instant::now()));
            self.focus_pane(window, cx);
        }
        cx.notify();
    }

    fn rename_session(&mut self, id: &str, title: &str) {
        let Some(l) = self.claude_list.as_mut() else { return };
        let title = title.trim();
        l.renaming = None;
        if title.is_empty() {
            return;
        }
        let root = l.root_of(id);
        match crate::claude::rename_session(root.as_deref(), &l.dir, id, title) {
            Ok(()) => {
                l.error = None;
                if let Some(s) = l.sessions.as_mut().and_then(|s| s.iter_mut().find(|s| s.id == id)) {
                    s.title = title.to_owned();
                }
            }
            Err(e) => l.error = Some(e.to_string()),
        }
    }

    fn delete_session(&mut self, id: &str) {
        let Some(l) = self.claude_list.as_mut() else { return };
        l.deleting = None;
        let root = l.root_of(id);
        match crate::claude::delete_session(root.as_deref(), &l.dir, id) {
            Ok(()) => {
                l.error = None;
                if let Some(list) = l.sessions.as_mut() {
                    list.retain(|s| s.id != id);
                }
            }
            Err(e) => l.error = Some(e.to_string()),
        }
    }

    fn start_session_rename(&mut self, id: String, title: String, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| {
            let mut f = Field::new("", cx);
            f.set_text(title, cx);
            f
        });
        let sid = id.clone();
        let sub = cx.subscribe_in(&field, window, move |this, f, ev: &FieldEvent, window, cx| {
            match ev {
                FieldEvent::Submit { .. } => {
                    let title = f.read(cx).text().to_owned();
                    this.rename_session(&sid, &title);
                    if let Some(l) = &this.claude_list {
                        window.focus(&l.filter.read(cx).focus.clone());
                    }
                }
                FieldEvent::Cancel => {
                    if let Some(l) = this.claude_list.as_mut() {
                        l.renaming = None;
                        window.focus(&l.filter.read(cx).focus.clone());
                    }
                }
                _ => {}
            }
            cx.notify();
        });
        window.focus(&field.read(cx).focus.clone());
        if let Some(l) = self.claude_list.as_mut() {
            l.renaming = Some((id, field, sub));
            l.deleting = None;
        }
        cx.notify();
    }

    /// The list open, under the button; a click elsewhere closes it.
    pub(super) fn claude_list_layer(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let l = self.claude_list.as_ref()?;
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let width = 400.;
        let vp = window.viewport_size();
        let x = (l.at.x - px(width - 30.)).max(px(8.)).min(vp.width - px(width + 8.));
        let y = l.at.y + px(16.);
        let row = |id: SharedString| div().id(id).h(px(30.)).px(px(10.)).flex().items_center().gap(px(8.)).rounded(px(8.)).text_size(px(13.));
        let mut items: Vec<AnyElement> = Vec::new();
        let news: Vec<Option<PathBuf>> = if l.accounts { l.roots.clone() } else { vec![None] };
        for (k, root) in news.into_iter().enumerate() {
            let text = match &root {
                Some(dir) => format!("＋  {} · {}", t.claude_history_new, crate::claude::account_label(dir)),
                None => format!("＋  {}", t.claude_history_new),
            };
            let pane = l.pane;
            items.push(
                row(SharedString::from(format!("cl-new-{k}")))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .hover(|s| s.bg(g.hover))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.claude_list = None;
                        this.launch_claude(pane, None, root.clone(), window, cx);
                    }))
                    .child(text)
                    .into_any_element(),
            );
        }
        items.push(div().h(px(1.)).my(px(4.)).bg(g.edge).into_any_element());
        items.push(div().px(px(10.)).py(px(6.)).rounded(px(10.)).bg(g.picked).border_1().border_color(g.edge).text_size(px(13.)).child(l.filter.clone()).into_any_element());
        let mut list: Vec<AnyElement> = Vec::new();
        match &l.sessions {
            None => list.push(div().px(px(10.)).py(px(8.)).text_size(px(12.5)).text_color(g.muted).child(t.claude_history_loading).into_any_element()),
            Some(_) => {
                let shown = l.shown(cx);
                if shown.is_empty() {
                    list.push(div().px(px(10.)).py(px(8.)).text_size(px(12.5)).text_color(g.muted).child(t.claude_history_none).into_any_element());
                }
                for (k, s) in shown.into_iter().enumerate() {
                    let (sid, title, root) = (s.id.clone(), s.title.clone(), s.root.clone());
                    // Being renamed: its field.
                    if let Some((_, field, _)) = l.renaming.as_ref().filter(|(id, ..)| *id == s.id) {
                        list.push(div().h(px(30.)).px(px(4.)).flex().items_center().child(div().flex_1().px(px(8.)).py(px(3.)).rounded(px(8.)).bg(g.hover).border_1().border_color(g.accent).text_size(px(13.)).child(field.clone())).into_any_element());
                        continue;
                    }
                    // Deleted: asked first, in the row.
                    if l.deleting.as_deref() == Some(s.id.as_str()) {
                        let yes = sid.clone();
                        list.push(
                            row(SharedString::from(format!("cl-del-{k}")))
                                .bg(with_alpha_hsla(colors::danger(), 0.15))
                                .child(div().flex_1().child(t.claude_history_delete_ask))
                                .child(
                                    div()
                                        .id(("cl-del-no", k))
                                        .px(px(10.))
                                        .py(px(3.))
                                        .rounded_full()
                                        .text_size(px(12.))
                                        .bg(g.hover)
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                            if let Some(l) = this.claude_list.as_mut() {
                                                l.deleting = None;
                                            }
                                            cx.notify();
                                        }))
                                        .child(t.cancel),
                                )
                                .child(
                                    div()
                                        .id(("cl-del-yes", k))
                                        .px(px(10.))
                                        .py(px(3.))
                                        .rounded_full()
                                        .text_size(px(12.))
                                        .bg(colors::danger())
                                        .text_color(gpui::white())
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            this.delete_session(&yes);
                                            cx.notify();
                                        }))
                                        .child(t.claude_history_delete),
                                )
                                .into_any_element(),
                        );
                        continue;
                    }
                    let group = SharedString::from(format!("cl-row-{k}"));
                    let icon = |key: &'static str, glyph: &'static str| {
                        div().id((key, k)).size(px(24.)).flex_none().rounded(px(6.)).flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(g.picked)).child(crate::ui::icons::icon(glyph, 14., g.muted))
                    };
                    let (rename_id, rename_title, delete_id, pane) = (sid.clone(), title.clone(), sid.clone(), l.pane);
                    list.push(
                        row(group.clone())
                            .group(group.clone())
                            .cursor_pointer()
                            .hover(|s| s.bg(g.hover))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.claude_list = None;
                                this.launch_claude(pane, Some(sid.clone()), root.clone(), window, cx);
                            }))
                            .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(title))
                            .when_some(s.root.as_deref().filter(|_| l.accounts), |d, dir| {
                                d.child(div().flex_none().px(px(6.)).py(px(1.)).rounded(px(5.)).text_size(px(11.)).bg(with_alpha_hsla(g.accent, 0.15)).text_color(g.accent).child(crate::claude::account_label(dir)))
                            })
                            .child(div().flex_none().text_size(px(11.5)).text_color(g.muted).group_hover(group.clone(), |s| s.invisible()).child(crate::i18n::ago(s.modified, t)))
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .gap(px(2.))
                                    .invisible()
                                    .group_hover(group, |s| s.visible())
                                    .child(icon("cl-rename", "pencil").on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.start_session_rename(rename_id.clone(), rename_title.clone(), window, cx);
                                    })))
                                    .child(icon("cl-delete", "trash").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(l) = this.claude_list.as_mut() {
                                            l.deleting = Some(delete_id.clone());
                                            l.renaming = None;
                                        }
                                        cx.notify();
                                    }))),
                            )
                            .into_any_element(),
                    );
                }
            }
        }
        items.push(div().id("cl-list").max_h(px(420.)).min_h_0().flex_shrink().overflow_y_scroll().flex().flex_col().gap(px(1.)).children(list).into_any_element());
        if let Some(e) = &l.error {
            items.push(div().px(px(10.)).text_size(px(12.)).text_color(colors::danger()).child(e.clone()).into_any_element());
        }
        Some(
            div()
                .id("claude-veil")
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.claude_list = None;
                        this.focus_pane(window, cx);
                        cx.notify();
                    }),
                )
                .child(
                    glass_panel(&g)
                        .id("claude-list")
                        .absolute()
                        .left(x)
                        .top(y)
                        .w(px(width))
                        // Within the window: the list of conversations gets shorter (and scrolls).
                        .max_h(vp.height - y - px(12.))
                        .p(px(8.))
                        .rounded(px(16.))
                        .bg(with_alpha_hsla(g.panel, 0.97))
                        .shadow(vec![BoxShadow { color: gpui::hsla(0., 0., 0., 0.4), offset: point(px(0.), px(16.)), blur_radius: px(40.), spread_radius: px(0.) }])
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .children(items),
                )
                .into_any_element(),
        )
    }
}

impl ClaudeList {
    pub(super) fn pane(&self) -> PaneId {
        self.pane
    }

    /// The conversations whose title holds what is typed.
    fn shown<'a>(&'a self, cx: &gpui::App) -> Vec<&'a Session> {
        let needle = self.filter.read(cx).text().trim().to_lowercase();
        self.sessions.iter().flatten().filter(|s| s.title.to_lowercase().contains(&needle)).collect()
    }

    /// Where conversation `id` is kept.
    fn root_of(&self, id: &str) -> Option<PathBuf> {
        self.sessions.as_ref()?.iter().find(|s| s.id == id)?.root.clone()
    }
}
