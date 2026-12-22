//! The notices: a command done (or failed) in a tab not in sight, or while Ronnie isn't in front; what
//! went wrong. Each one shows as a toast for a few seconds (where the settings say), and is kept under
//! the bell until the user sees what it is about (its tab), follows it or dismisses it. Away from
//! Ronnie, the system's notification tells it.

use std::time::{Duration, Instant};

use gpui::{AnyElement, ClickEvent, Context, FontWeight, SharedString, Window, div, prelude::*, px};

use super::{GAP, Shell, glass_panel, with_alpha_hsla};
use crate::pane::PaneId;
use crate::ui::Look;

/// How long a toast shows.
const LIFE: Duration = Duration::from_secs(7);
/// The notices kept at most: the oldest go beyond.
const KEPT: usize = 50;

pub(super) struct Notice {
    id: u64,
    ok: bool,
    title: String,
    body: String,
    at: chrono::DateTime<chrono::Local>,
    /// The pane it is about (its tab leads to it); none: what went wrong, kept until dismissed.
    pane: Option<PaneId>,
    /// A notice from Claude: where it leads once accepted.
    lead: Option<Lead>,
    /// Seen (its tab shown, followed, the bell opened): no longer counted on the bell, still listed
    /// under it until deleted.
    seen: bool,
}

/// Where a notice from Claude leads.
#[derive(Clone, PartialEq)]
pub(super) enum Lead {
    Pane(PaneId),
    /// A saved profile (opened), an SSH server (connected to).
    Item(uuid::Uuid),
    /// A note (shown on the notes page), or the notes.
    Note(uuid::Uuid),
    Notes,
    /// A mail caught (shown on the mail catcher's page; none: the list).
    Mail(String),
    /// The Dev page.
    Dev,
    /// A PHP project (its card picked).
    Project(uuid::Uuid),
    /// A page of the dock (Music, Suivi, SSH...).
    Page(crate::config::Category),
    /// The settings.
    Settings,
}

pub(super) struct Toast {
    notice: u64,
    at: Instant,
}

/// "45 s", "2 min 14 s", "1 h 03 min".
fn format_duration(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min {:02} s", s / 60, s % 60),
        _ => format!("{} h {:02} min", s / 3600, s / 60 % 60),
    }
}

impl Shell {
    /// Keeps a notice until seen, shown as a toast if `toast`.
    pub(super) fn notice(&mut self, ok: bool, title: String, body: String, pane: Option<PaneId>, toast: bool) {
        self.next_notice += 1;
        let id = self.next_notice;
        self.to_log.push(super::notifpage::Logged::new(ok, title.clone(), body.clone(), pane));
        self.notices.push(Notice { id, ok, title, body, at: chrono::Local::now(), pane, lead: None, seen: false });
        if self.notices.len() > KEPT {
            self.notices.remove(0);
        }
        if toast {
            self.toasts.push(Toast { notice: id, at: Instant::now() });
        }
    }

    /// A notice from Claude: what it did or proposes, and where it leads once accepted.
    /// A notice that leads somewhere when followed.
    pub(super) fn lead_notice(&mut self, title: String, body: String, lead: Lead) {
        self.notice(true, title, body, None, true);
        if let Some(l) = self.to_log.last_mut() {
            l.lead = Some(lead.clone());
        }
        if let Some(n) = self.notices.last_mut() {
            n.lead = Some(lead);
        }
    }

    pub(super) fn claude_notice(&mut self, title: &str, body: String, lead: Lead) {
        self.notice(true, title.to_owned(), body, None, true);
        if let Some(l) = self.to_log.last_mut() {
            l.lead = Some(lead.clone());
        }
        if let Some(n) = self.notices.last_mut() {
            n.lead = Some(lead);
        }
    }

    fn forget_notice(&mut self, id: u64) {
        self.notices.retain(|n| n.id != id);
        self.toasts.retain(|t| t.notice != id);
    }

    /// Seen: its toast gone, no longer counted, still under the bell.
    fn see_notice(&mut self, id: u64) {
        if let Some(n) = self.notices.iter_mut().find(|n| n.id == id) {
            n.seen = true;
        }
        self.toasts.retain(|t| t.notice != id);
    }

    /// The bell opened: every notice seen.
    pub(super) fn see_all_notices(&mut self) {
        for n in &mut self.notices {
            n.seen = true;
        }
    }

    /// Every second: the commands that ended, what went wrong, the notices seen.
    pub(super) fn tell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.watch_servers(window, cx);
        let t = self.config.settings.language.strings();
        // What went wrong: written in the log, and shown until dismissed.
        for e in std::mem::take(&mut self.errors) {
            crate::log::error(&e);
            self.notice(false, t.error_title.to_owned(), e, None, true);
        }
        let focused = window.is_window_active();
        let settings = self.config.settings.clone();
        let accent = cx.global::<Look>().theme.accent;
        let mut told = Vec::new();
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let shown = i == self.active && self.settings_page.is_none();
            // Taken even when not told, not to report old commands once turned on.
            let mut finished = Vec::new();
            for pane in tab.panes.values() {
                let ended = pane.update(cx, |p, _| p.term.take_finished());
                // In sight, a failure flashes the pane.
                if shown && ended.iter().any(|f| f.code.is_some_and(|c| c != 0)) {
                    pane.update(cx, |p, cx| {
                        p.term.flash(accent);
                        cx.notify();
                    });
                }
                finished.extend(ended);
            }
            let long = finished.into_iter().filter(|f| settings.notify_commands && f.duration.as_secs() >= settings.notify_after).last();
            let Some(done) = long.filter(|_| !(shown && focused)) else { continue };
            let ok = done.code.is_none_or(|c| c == 0);
            let command = done.command.clone().unwrap_or_else(|| t.command_generic.to_owned());
            let duration = format_duration(done.duration);
            if !shown {
                tab.done = Some((ok, format!("{} {command}  ·  {duration}", if ok { "✓" } else { "✗" })));
            }
            let title = match done.code.filter(|c| *c != 0) {
                Some(code) => t.command_failed.replace("{code}", &code.to_string()),
                None => t.command_done.to_owned(),
            };
            // Where: its profile (or server, or the tab's name), then the pane's title.
            let pane_title = tab.title(cx).to_string();
            let place = tab
                .profile
                .and_then(|id| self.config.profiles.iter().find(|p| p.id == id).map(|p| p.name(t.untitled).to_owned()))
                .or_else(|| tab.ssh.and_then(|id| self.config.ssh.iter().find(|h| h.id == id).map(|h| h.name.clone())))
                .or_else(|| tab.name.clone());
            let place = match place {
                Some(p) if !p.is_empty() && p != pane_title => format!("{p} › {pane_title}"),
                _ => pane_title,
            };
            let body = format!("{command}\n{place}  ·  {duration}");
            // Ronnie in front, another tab shown: a notice in the window, the system's, or both, as
            // chosen; away: the system's.
            if !focused || settings.notify_style.system() {
                crate::notify::send(&title, &body);
            }
            told.push((ok, title, body, tab.focused, focused && settings.notify_style.in_app()));
        }
        // Away: the user's attention asked (the Dock bounces, the taskbar flashes).
        if !told.is_empty() && !focused {
            crate::ui::attention::request(window);
        }
        for (ok, title, body, pane, toast) in told {
            self.notice(ok, title, body, Some(pane), toast);
        }
        if let Some(tab) = self.tabs.get_mut(self.active).filter(|_| self.settings_page.is_none()) {
            tab.done = None;
        }
        // Seen: those about a pane of the tab in sight (while Ronnie is in front).
        if focused && self.settings_page.is_none() {
            let leaves = self.tabs.get(self.active).map(|t| t.layout.leaves()).unwrap_or_default();
            for n in self.notices.iter_mut().filter(|n| n.pane.is_some_and(|p| leaves.contains(&p)) || matches!(&n.lead, Some(Lead::Pane(p)) if leaves.contains(p))) {
                n.seen = true;
            }
        }
        // Toasts last a few seconds, longer while Ronnie isn't in front (still there when it's back).
        if !focused {
            for toast in &mut self.toasts {
                toast.at = toast.at.max(Instant::now() - Duration::from_secs(1));
            }
        }
        let notices = &self.notices;
        self.toasts.retain(|t| t.at.elapsed() < LIFE && notices.iter().any(|n| n.id == t.notice));
        let extra = self.toasts.len().saturating_sub(4);
        self.toasts.drain(..extra);
        self.log_notices(cx);
        cx.notify();
    }

    /// Development: `n` notices made up, of every kind, under the bell and in the history (spread over
    /// the last ten days there, to try its filters and pages).
    fn fake_notices(&mut self, n: usize, cx: &mut Context<Self>) {
        let pane = self.tabs.get(self.active).map(|t| t.focused);
        let commands = ["npm run build", "cargo test", "composer install", "git pull --rebase", "php artisan migrate", "docker compose up -d", "rsync -av dist/ prod:/var/www", "pytest -q", "make release", "terraform apply"];
        let tabs = ["api", "front", "prod-web-01", "backoffice", "bipbip", "staging"];
        let errors = ["SFTP : connexion refusée (prod-web-01)", "Impossible d’écrire config.json : disque plein", "La sauvegarde automatique a échoué : dossier introuvable", "SSH : clé d’hôte changée pour staging"];
        let now = chrono::Local::now().timestamp();
        let mut log = Vec::with_capacity(n);
        for k in 0..n {
            // A made-up spread: mostly commands, some failures, errors, Claude, mails.
            let (ok, title, body, leads) = match k % 7 {
                0 | 1 | 2 => (true, "Commande terminée".to_owned(), format!("{}\n{}  ·  {} min {:02} s", commands[k % commands.len()], tabs[k % tabs.len()], k % 9 + 1, (k * 7) % 60), true),
                3 => (false, format!("Commande échouée (code {})", k % 3 + 1), format!("{}\n{}  ·  {} s", commands[(k + 3) % commands.len()], tabs[(k + 1) % tabs.len()], k * 3 + 12), true),
                4 => (false, "Erreur".to_owned(), errors[k % errors.len()].to_owned(), false),
                5 => (true, "Claude a ajouté une note".to_owned(), format!("Idées pour la refonte n° {k}"), false),
                _ => (true, "Nouveau mail capté".to_owned(), format!("De : app@exemple.test\nObjet : Commande #{} confirmée", 1000 + k), false),
            };
            let pane = pane.filter(|_| leads);
            self.notice(ok, title.clone(), body.clone(), pane, false);
            let mut entry = super::notifpage::Logged::new(ok, title, body, pane);
            entry.at = now - (k as i64) * 4 * 3600 - (k as i64 * 977) % 3600;
            log.push(entry);
        }
        // Into the history directly (with their made-up times), not a second time.
        self.to_log.truncate(self.to_log.len().saturating_sub(n));
        let history = &mut cx.global_mut::<super::Shared>().notif_log;
        for entry in log.into_iter().rev() {
            history.push(entry);
        }
    }

    /// A notice followed: its tab shown.
    fn follow(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let notice = self.notices.iter().find(|n| n.id == id);
        let (pane, lead) = (notice.and_then(|n| n.pane), notice.and_then(|n| n.lead.clone()));
        self.see_notice(id);
        match lead {
            Some(lead) => self.go_lead(lead, window, cx),
            None => {
                if let Some(pane) = pane {
                    self.go_lead(Lead::Pane(pane), window, cx);
                }
            }
        }
    }

    /// Where a notice leads (or Claude asked to go): shown at once.
    pub(super) fn go_lead(&mut self, lead: Lead, window: &mut Window, cx: &mut Context<Self>) {
        let pane = match Some(lead) {
            Some(Lead::Item(item)) => {
                self.settings_page = None;
                self.open_item(item, window, cx);
                return;
            }
            Some(Lead::Note(note)) => {
                self.settings_page = None;
                self.open_notes(window, cx);
                cx.global_mut::<super::Shared>().notes.show(note);
                return;
            }
            Some(Lead::Notes) => {
                self.settings_page = None;
                self.open_notes(window, cx);
                return;
            }
            Some(Lead::Mail(id)) => {
                self.settings_page = None;
                self.open_mail(&id, window, cx);
                return;
            }
            Some(Lead::Dev) => {
                self.settings_page = None;
                self.open_dev(None, window, cx);
                return;
            }
            Some(Lead::Project(id)) => {
                self.settings_page = None;
                self.open_projects(Some(id), window, cx);
                return;
            }
            Some(Lead::Pane(p)) => Some(p),
            Some(Lead::Page(c)) => {
                self.settings_page = None;
                self.island_action(super::panebar::PaneAction::Category(c), window, cx);
                return;
            }
            Some(Lead::Settings) => {
                self.open_settings(None, cx);
                return;
            }
            None => None,
        };
        if let Some(pane) = pane
            && let Some(i) = self.tabs.iter().position(|t| t.layout.leaves().contains(&pane))
        {
            self.settings_page = None;
            if let Some(tab) = self.tabs.get_mut(i) {
                tab.focused = pane;
            }
            self.show(i, window, cx);
        }
        cx.notify();
    }

    pub(super) fn unread(&self) -> usize {
        self.notices.iter().filter(|n| !n.seen).count()
    }

    /// The toasts, where the settings put them.
    pub(super) fn toasts_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.toasts.is_empty() {
            return None;
        }
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let place = self.config.settings.toast_position;
        let items: Vec<AnyElement> = self
            .toasts
            .iter()
            .rev()
            .filter_map(|toast| {
                let n = self.notices.iter().find(|n| n.id == toast.notice)?;
                let id = n.id;
                let mark = if n.ok { g.accent } else { crate::ui::colors::danger() };
                let left = 1.0 - toast.at.elapsed().as_secs_f32() / LIFE.as_secs_f32();
                let go = if n.lead.is_some() { t.claude_show } else { t.go_to_tab };
                let leads = n.pane.is_some() || n.lead.is_some();
                Some(
                    glass_panel(&g)
                        .id(("toast", id))
                        .w(px(330.))
                        .p(px(14.))
                        .rounded(px(18.))
                        .bg(with_alpha_hsla(g.panel, 0.97))
                        .border_1()
                        .border_color(with_alpha_hsla(mark, 0.5))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.follow(id, window, cx)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(div().size(px(22.)).flex_none().rounded_full().bg(with_alpha_hsla(mark, 0.18)).text_color(mark).flex().items_center().justify_center().text_size(px(12.)).child(if n.ok { "✓" } else { "✗" }))
                                .child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).child(n.title.clone())),
                        )
                        .child(div().text_size(px(12.5)).text_color(g.muted).line_clamp(4).child(n.body.clone()))
                        .child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .pt(px(4.))
                                .when(leads, |d| {
                                    d.child(div().id(("toast-go", id)).px(px(12.)).py(px(5.)).rounded(px(9.)).bg(mark).text_color(g.on_accent).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child(format!("{go}  →")))
                                })
                                .child(
                                    div()
                                        .id(("toast-close", id))
                                        .px(px(12.))
                                        .py(px(5.))
                                        .rounded(px(9.))
                                        .bg(g.picked)
                                        .text_size(px(12.5))
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            cx.stop_propagation();
                                            this.see_notice(id);
                                            cx.notify();
                                        }))
                                        .child(t.close),
                                ),
                        )
                        .child(div().h(px(2.)).rounded_full().bg(g.picked).child(div().h_full().rounded_full().bg(with_alpha_hsla(g.accent, 0.6)).w(gpui::relative(left.clamp(0., 1.)))))
                        .into_any_element(),
                )
            })
            .collect();
        // Lined up with the page's edges (right of the island when it shows), not the window's.
        let page_left = if self.island_shown { GAP + self.island_w() + GAP } else { GAP };
        let column = div().absolute().flex().gap(px(10.)).py(px(10.));
        let column = if place.top() { column.top(px(GAP + self.header_h())).flex_col() } else { column.bottom(px(GAP)).flex_col_reverse() };
        let column = match place.side() {
            -1 => column.left(px(page_left)).items_start(),
            0 => column.left(px(page_left)).right(px(GAP)).items_center(),
            _ => column.right(px(GAP)).items_end(),
        };
        Some(column.children(items).into_any_element())
    }

    /// The notices kept, newest first, under the bell (those seen faded); each deleted by its cross.
    pub(super) fn notices_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let items: Vec<AnyElement> = self
            .notices
            .iter()
            .rev()
            .map(|n| {
                let id = n.id;
                let mark = if n.ok { g.accent } else { crate::ui::colors::danger() };
                let group = SharedString::from(format!("notice-{id}"));
                div()
                    .id(("notice", id))
                    .group(group.clone())
                    .flex()
                    .gap(px(12.))
                    .p(px(12.))
                    .rounded(px(16.))
                    .bg(g.hover)
                    .when(n.seen, |d| d.opacity(0.7))
                    .cursor_pointer()
                    .hover(|s| s.bg(g.picked))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.follow(id, window, cx)))
                    .child(div().size(px(26.)).flex_none().rounded(px(9.)).bg(with_alpha_hsla(mark, 0.2)).text_color(mark).flex().items_center().justify_center().child(if n.ok { "✓" } else { "✗" }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().flex().gap(px(8.)).child(div().flex_1().text_size(px(13.)).font_weight(FontWeight::BOLD).child(n.title.clone())).child(div().text_size(px(11.)).text_color(g.muted).child(n.at.format("%H:%M").to_string())))
                            .child(div().text_size(px(12.)).text_color(g.muted).line_clamp(3).child(n.body.clone())),
                    )
                    .child(
                        div()
                            .id(("notice-x", id))
                            .size(px(22.))
                            .flex_none()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.))
                            .text_color(g.muted)
                            .cursor_pointer()
                            .hover(|s| s.bg(with_alpha_hsla(crate::ui::colors::danger(), 0.18)).text_color(crate::ui::colors::danger()))
                            .group_hover(group, |s| s.bg(g.picked))
                            .tooltip(super::tree::tooltip(t.notifs_delete))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.forget_notice(id);
                                cx.notify();
                            }))
                            .child("✕"),
                    )
                    .into_any_element()
            })
            .collect();
        glass_panel(&g)
            .id("notices")
            .occlude()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // A click anywhere else closes it (a menu of the window's own, opened from it, aside).
            .on_mouse_down_out(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                if this.notifs_open {
                    this.notifs_open = false;
                    this.notifs_closed = Some(std::time::Instant::now());
                    cx.notify();
                }
            }))
            .bg(with_alpha_hsla(g.panel, 0.95))
            .absolute()
            .top(px(GAP + self.header_h()))
            .right(px(GAP))
            .w(px(380.))
            .max_h(px(560.))
            .p(px(14.))
            .rounded(px(24.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .pb(px(6.))
                    .child(div().flex_1().text_size(px(16.)).font_weight(FontWeight::BOLD).child(t.notices_title))
                    .when(!self.notices.is_empty(), |d| {
                        d.child(
                            div()
                                .id("notices-clear")
                                .px(px(10.))
                                .py(px(4.))
                                .rounded_full()
                                .text_size(px(12.))
                                .bg(g.picked)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.notices.clear();
                                    this.toasts.clear();
                                    cx.notify();
                                }))
                                .child(t.notices_clear),
                        )
                    }),
            )
            .map(|d| {
                if items.is_empty() {
                    d.child(div().py(px(10.)).text_size(px(12.5)).text_color(g.muted).child(t.notifs_none_new))
                } else {
                    d.child(div().id("notices-list").flex_shrink().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(6.)).children(items))
                }
            })
            // The history: every notice, seen or not.
            .child(
                div()
                    .id("notices-all")
                    .mt(px(4.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .py(px(8.))
                    .rounded(px(12.))
                    .bg(g.hover)
                    .cursor_pointer()
                    .hover(|s| s.bg(g.picked))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_notifs(window, cx)))
                    .child(t.notifs_see_all)
                    .child(crate::ui::icons::icon("chevron-right", 13., g.muted)),
            )
            // Development builds: notices made up, to try the bell and the history.
            .when(!crate::config::OFFICIAL, |d| {
                d.child(
                    div()
                        .id("notices-fake")
                        .flex_none()
                        .py(px(5.))
                        .flex()
                        .justify_center()
                        .rounded(px(10.))
                        .text_size(px(11.5))
                        .text_color(g.muted)
                        .cursor_pointer()
                        .hover(|s| s.bg(g.hover))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.fake_notices(50, cx);
                            cx.notify();
                        }))
                        .child("+ 50 notifications de test (dev)"),
                )
            })
            .into_any_element()
    }
}
