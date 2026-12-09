//! The notifications' history: every notice Ronnie gave (a command done or failed, what went wrong,
//! what Claude did…), the latest 500 kept in notifications.json, shared by the windows. Its page,
//! opened from the bell's panel, lists them a page at a time, searched and filtered by state and date.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, ClickEvent, Context, Entity, FontWeight, Hsla, SharedString, Subscription, Window,
    div, prelude::*, px,
};
use serde::{Deserialize, Serialize};

use super::notices::Lead;
use super::trackpage::text;
use super::{Page, Shell, with_alpha_hsla};
use crate::pane::PaneId;
use crate::ui::colors::Glass;
use crate::ui::field::{Field, FieldEvent};
use crate::ui::icons::icon;

/// The notices kept in the history: the oldest go beyond.
pub(super) const KEPT: usize = 500;
/// The notices on a page of the history.
const PER_PAGE: usize = 25;
/// A first click on « Clear history » waits this long for the second.
const CONFIRM_FOR: Duration = Duration::from_secs(4);

/// A notice as the history keeps it. Where it leads lasts only while Ronnie runs.
#[derive(Serialize, Deserialize, Clone)]
pub(super) struct Logged {
    #[serde(default)]
    id: u64,
    /// When, in seconds since 1970.
    pub(super) at: i64,
    ok: bool,
    title: String,
    #[serde(default)]
    body: String,
    #[serde(skip)]
    pane: Option<PaneId>,
    #[serde(skip)]
    pub(super) lead: Option<Lead>,
}

impl Logged {
    pub(super) fn new(ok: bool, title: String, body: String, pane: Option<PaneId>) -> Self {
        Logged {
            id: 0,
            at: chrono::Local::now().timestamp(),
            ok,
            title,
            body,
            pane,
            lead: None,
        }
    }

    fn when(&self) -> Option<chrono::DateTime<chrono::Local>> {
        chrono::DateTime::from_timestamp(self.at, 0).map(|d| d.with_timezone(&chrono::Local))
    }

    fn leads(&self) -> bool {
        self.pane.is_some() || self.lead.is_some()
    }
}

/// The history, shared by the windows (`Shared::notif_log`), written when it changed.
#[derive(Default)]
pub struct NotifLog {
    entries: Vec<Logged>,
    next: u64,
    dirty: bool,
}

fn log_path() -> Option<std::path::PathBuf> {
    crate::config::config_dir().map(|d| d.join("notifications.json"))
}

impl NotifLog {
    pub fn load() -> Self {
        let mut entries: Vec<Logged> = match crate::config::load(log_path()) {
            Ok(entries) => entries,
            Err(e) => {
                crate::log::error(&format!("{e:#}"));
                Vec::new()
            }
        };
        let extra = entries.len().saturating_sub(KEPT);
        entries.drain(..extra);
        for (i, e) in entries.iter_mut().enumerate() {
            e.id = i as u64 + 1;
        }
        NotifLog {
            next: entries.len() as u64,
            entries,
            dirty: false,
        }
    }

    pub(super) fn push(&mut self, mut entry: Logged) {
        self.next += 1;
        entry.id = self.next;
        self.entries.push(entry);
        let extra = self.entries.len().saturating_sub(KEPT);
        self.entries.drain(..extra);
        self.dirty = true;
    }

    fn remove(&mut self, id: u64) {
        self.entries.retain(|e| e.id != id);
        self.dirty = true;
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.dirty = true;
    }

    /// Writes the history if it changed; what went wrong.
    pub fn save(&mut self) -> Option<String> {
        if !self.dirty {
            return None;
        }
        let path = log_path()?;
        match crate::config::save(&path, &self.entries) {
            Ok(()) => {
                self.dirty = false;
                None
            }
            Err(e) => {
                // Not again every second: the next notice retries.
                self.dirty = false;
                Some(format!("{e:#}"))
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    All,
    Ok,
    Failed,
}

#[derive(Clone, Copy, PartialEq)]
enum Period {
    Always,
    Today,
    Week,
    Month,
}

#[derive(Clone)]
enum Act {
    State(State),
    Period(Period),
    ClearFilter,
    Page(usize),
    Clear,
    Follow(u64),
    Delete(u64),
    Close,
}

pub(super) struct NotifsUi {
    filter: Entity<Field>,
    _filter_sub: Subscription,
    state: State,
    period: Period,
    page: usize,
    confirm: Option<Instant>,
}

/// "Today 14:32", "Yesterday 09:05", "03/12/2026 18:40".
fn stamp(at: chrono::DateTime<chrono::Local>, fr: bool) -> String {
    let today = chrono::Local::now().date_naive();
    let day = at.date_naive();
    let time = at.format("%H:%M");
    if day == today {
        format!("{} {time}", if fr { "Aujourd’hui" } else { "Today" })
    } else if today.pred_opt() == Some(day) {
        format!("{} {time}", if fr { "Hier" } else { "Yesterday" })
    } else if fr {
        at.format("%d/%m/%Y %H:%M").to_string()
    } else {
        at.format("%Y-%m-%d %H:%M").to_string()
    }
}

fn button(
    g: &Glass,
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    picked: bool,
    enabled: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(11.))
        .py(px(4.))
        .rounded(px(8.))
        .text_size(px(12.5))
        .whitespace_nowrap()
        .map(|d| match (picked, enabled) {
            (true, _) => d.bg(g.accent).text_color(g.on_accent),
            (false, true) => d
                .bg(g.hover)
                .text_color(g.text)
                .cursor_pointer()
                .hover(|s| s.bg(g.picked)),
            (false, false) => d.bg(g.hover).text_color(with_alpha_hsla(g.muted, 0.5)),
        })
        .child(label.into())
}

impl Shell {
    fn ensure_notifs_ui(&mut self, cx: &mut Context<Self>) {
        if self.notifs_ui.is_some() {
            return;
        }
        let t = self.config.settings.language.strings();
        let filter = cx.new(|cx| Field::new(t.notifs_filter_hint, cx));
        // A new search: from its first page.
        let sub = cx.subscribe(&filter, |this: &mut Self, _, _: &FieldEvent, cx| {
            if let Some(u) = this.notifs_ui.as_mut() {
                u.page = 0;
            }
            cx.notify();
        });
        self.notifs_ui = Some(NotifsUi {
            filter,
            _filter_sub: sub,
            state: State::All,
            period: Period::Always,
            page: 0,
            confirm: None,
        });
    }

    pub(super) fn open_notifs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Some(Page::Notes) {
            cx.global_mut::<super::Shared>().notes.flush();
        }
        self.ensure_notifs_ui(cx);
        if let Some(u) = self.notifs_ui.as_mut() {
            u.page = 0;
        }
        self.notifs_open = false;
        self.settings_page = None;
        self.page = Some(Page::Notifs);
        if let Some(u) = self.notifs_ui.as_ref() {
            window.focus(&u.filter.read(cx).focus.clone());
        }
        cx.notify();
    }

    /// The notices given since the last second: into the history.
    pub(super) fn log_notices(&mut self, cx: &mut Context<Self>) {
        if self.to_log.is_empty() {
            return;
        }
        let log = &mut cx.global_mut::<super::Shared>().notif_log;
        for entry in self.to_log.drain(..) {
            log.push(entry);
        }
    }

    fn notifs_act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(u) = self.notifs_ui.as_mut() else {
            return;
        };
        match act {
            Act::State(s) => {
                u.state = s;
                u.page = 0;
            }
            Act::Period(p) => {
                u.period = p;
                u.page = 0;
            }
            Act::ClearFilter => u.filter.clone().update(cx, |f, cx| f.set_text("", cx)),
            Act::Page(p) => u.page = p,
            Act::Clear => {
                if u.confirm.is_some_and(|at| at.elapsed() < CONFIRM_FOR) {
                    u.confirm = None;
                    u.page = 0;
                    cx.global_mut::<super::Shared>().notif_log.clear();
                } else {
                    u.confirm = Some(Instant::now());
                    cx.global::<super::Shared>()
                        .waker
                        .request_repaint_after(CONFIRM_FOR + Duration::from_millis(50));
                }
            }
            Act::Follow(id) => {
                let entry = cx
                    .global::<super::Shared>()
                    .notif_log
                    .entries
                    .iter()
                    .find(|e| e.id == id)
                    .cloned();
                if let Some(e) = entry {
                    match (e.lead, e.pane) {
                        (Some(lead), _) => self.go_lead(lead, window, cx),
                        (None, Some(pane)) => self.go_lead(Lead::Pane(pane), window, cx),
                        _ => {}
                    }
                }
            }
            Act::Delete(id) => cx.global_mut::<super::Shared>().notif_log.remove(id),
            Act::Close => {
                self.page = None;
                if !self.tabs.is_empty() {
                    self.show(self.active.min(self.tabs.len() - 1), window, cx);
                }
            }
        }
        cx.notify();
    }

    fn notifs_on(
        &self,
        act: Act,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.notifs_act(act.clone(), window, cx);
        })
    }

    /// The history: its search and filters, a page of notices, the pages.
    pub(super) fn notifs_view(&mut self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_notifs_ui(cx);
        let t = self.config.settings.language.strings();
        let fr = self.config.settings.language == crate::i18n::Lang::Fr;
        let u = self.notifs_ui.as_mut().unwrap();
        if u.confirm.is_some_and(|at| at.elapsed() >= CONFIRM_FOR) {
            u.confirm = None;
        }
        let u = self.notifs_ui.as_ref().unwrap();
        let query = u.filter.read(cx).text().to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let now = chrono::Local::now();
        let today = now.date_naive();
        let log = &cx.global::<super::Shared>().notif_log;
        let total = log.entries.len();
        let mut shown: Vec<Logged> = log
            .entries
            .iter()
            .rev()
            .filter(|e| match u.state {
                State::All => true,
                State::Ok => e.ok,
                State::Failed => !e.ok,
            })
            .filter(|e| {
                let Some(at) = e.when() else {
                    return u.period == Period::Always;
                };
                match u.period {
                    Period::Always => true,
                    Period::Today => at.date_naive() == today,
                    Period::Week => now.signed_duration_since(at).num_days() < 7,
                    Period::Month => now.signed_duration_since(at).num_days() < 30,
                }
            })
            .filter(|e| {
                if words.is_empty() {
                    return true;
                }
                let hay = format!("{}\n{}", e.title, e.body).to_lowercase();
                words.iter().all(|w| hay.contains(w))
            })
            .cloned()
            .collect();
        // Newest first by their time (stable: those of the same second as they came).
        shown.sort_by(|a, b| b.at.cmp(&a.at));
        let pages = shown.len().div_ceil(PER_PAGE).max(1);
        let page = u.page.min(pages - 1);
        let (state, period, confirm) = (u.state, u.period, u.confirm.is_some());
        let filtering = !query.is_empty();
        let filter = u.filter.clone();

        // The title, how many, clearing, closing.
        let count = if shown.len() == total {
            t.notifs_count.replace("{n}", &total.to_string())
        } else {
            t.notifs_count_of
                .replace("{n}", &shown.len().to_string())
                .replace("{total}", &total.to_string())
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(icon("bell", 18., g.accent))
            .child(text(19., g.text, t.notifs_history))
            .child(text(
                12.5,
                g.muted,
                format!("{count}  ·  {}", t.notifs_kept),
            ))
            .child(div().flex_1())
            .when(total > 0, |d| {
                d.child(
                    div()
                        .id("notifs-clear")
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(11.))
                        .py(px(4.))
                        .rounded(px(8.))
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .map(|d| {
                            if confirm {
                                d.bg(crate::ui::colors::danger()).text_color(g.on_accent)
                            } else {
                                d.bg(g.hover).text_color(g.text).hover(|s| s.bg(g.picked))
                            }
                        })
                        .child(icon(
                            "trash",
                            13.,
                            if confirm { g.on_accent } else { g.muted },
                        ))
                        .child(if confirm {
                            t.notifs_clear_confirm
                        } else {
                            t.notifs_clear_history
                        })
                        .on_click(self.notifs_on(Act::Clear, cx)),
                )
            })
            .child(
                super::dbpage::icon_button(g, "notifs-close", "x", t.close)
                    .on_click(self.notifs_on(Act::Close, cx)),
            );

        // The search, the state, the period.
        let states = [
            (State::All, t.notifs_all),
            (State::Ok, t.notifs_ok),
            (State::Failed, t.notifs_failed),
        ];
        let periods = [
            (Period::Always, t.notifs_any_time),
            (Period::Today, t.notifs_today),
            (Period::Week, t.notifs_week),
            (Period::Month, t.notifs_month),
        ];
        let toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(div().w(px(280.)).child(super::dbpage::field_box(g, filter)))
                    .when(filtering, |d| {
                        d.child(
                            super::dbpage::icon_button(g, "notifs-clear-filter", "x", t.close)
                                .on_click(self.notifs_on(Act::ClearFilter, cx)),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap(px(4.))
                    .children(states.iter().enumerate().map(|(i, &(s, label))| {
                        button(g, ("notifs-state", i), label, state == s, true)
                            .on_click(self.notifs_on(Act::State(s), cx))
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap(px(4.))
                    .children(periods.iter().enumerate().map(|(i, &(p, label))| {
                        button(g, ("notifs-period", i), label, period == p, true)
                            .on_click(self.notifs_on(Act::Period(p), cx))
                    })),
            );

        // A page of the notices, newest first.
        let rows: Vec<AnyElement> = shown
            .iter()
            .skip(page * PER_PAGE)
            .take(PER_PAGE)
            .map(|e| {
                let mark: Hsla = if e.ok {
                    g.accent
                } else {
                    crate::ui::colors::danger()
                };
                let leads = e.leads();
                let when = e.when().map(|at| stamp(at, fr)).unwrap_or_default();
                div()
                    .id(("notif-row", e.id))
                    .flex()
                    .gap(px(12.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .bg(g.hover)
                    .when(leads, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(g.picked))
                            .on_click(self.notifs_on(Act::Follow(e.id), cx))
                    })
                    .child(
                        div()
                            .size(px(24.))
                            .flex_none()
                            .rounded(px(8.))
                            .bg(with_alpha_hsla(mark, 0.2))
                            .text_color(mark)
                            .text_size(px(12.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(if e.ok { "✓" } else { "✗" }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(10.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::BOLD)
                                            .child(e.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_size(px(11.5))
                                            .text_color(g.muted)
                                            .child(when),
                                    ),
                            )
                            .when(!e.body.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(g.muted)
                                        .line_clamp(3)
                                        .child(e.body.clone()),
                                )
                            }),
                    )
                    .when(leads, |d| {
                        d.child(div().flex_none().flex().items_center().child(icon(
                            "chevron-right",
                            14.,
                            g.muted,
                        )))
                    })
                    // Deleted from the history.
                    .child(
                        div()
                            .id(("notif-delete", e.id))
                            .size(px(24.))
                            .flex_none()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(g.muted)
                            .hover(|s| {
                                s.bg(with_alpha_hsla(crate::ui::colors::danger(), 0.18))
                                    .text_color(crate::ui::colors::danger())
                            })
                            .tooltip(super::tree::tooltip(t.notifs_delete))
                            .on_click(self.notifs_on(Act::Delete(e.id), cx))
                            .child("✕"),
                    )
                    .into_any_element()
            })
            .collect();
        let list: AnyElement = if rows.is_empty() {
            div()
                .pt(px(12.))
                .child(text(
                    12.5,
                    g.muted,
                    if total == 0 {
                        t.notifs_nothing
                    } else {
                        t.notifs_empty
                    },
                ))
                .into_any_element()
        } else {
            div()
                .id("notifs-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(rows)
                .into_any_element()
        };

        // The pages.
        let footer = div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .pt(px(4.))
            .child(
                button(
                    g,
                    "notifs-prev",
                    format!("←  {}", t.notifs_prev),
                    false,
                    page > 0,
                )
                .when(page > 0, |d| {
                    d.on_click(self.notifs_on(Act::Page(page - 1), cx))
                }),
            )
            .child(text(
                12.5,
                g.muted,
                t.notifs_page
                    .replace("{n}", &(page + 1).to_string())
                    .replace("{total}", &pages.to_string()),
            ))
            .child(
                button(
                    g,
                    "notifs-next",
                    format!("{}  →", t.notifs_next),
                    false,
                    page + 1 < pages,
                )
                .when(page + 1 < pages, |d| {
                    d.on_click(self.notifs_on(Act::Page(page + 1), cx))
                }),
            );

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
                    .gap(px(12.))
                    .p(px(20.))
                    .rounded(px(14.))
                    .bg(with_alpha_hsla(g.hover, (g.hover.a * 0.6).max(0.03)))
                    .border_1()
                    .border_color(g.edge)
                    .child(header)
                    .child(toolbar)
                    .child(list)
                    .when(pages > 1, |d| d.child(footer)),
            )
            .into_any_element()
    }
}
