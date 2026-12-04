//! The tracking page, in place of the tabs (the dock's clock): every project as cards by client, or
//! every task as one table (filtered by client, project, state, words, and by the columns' values); or
//! one project with its tabs — overview, time spent (by day, filtered, saved as CSV), quotes with their
//! planned tasks and sub-tasks, hour counters, Claude — and the windows to write in (trackforms.rs).
//! The island lists the projects by client. As egui's (app/trackui.rs); the data is shared by the
//! windows (`Shared::track`, see trackdata.rs).

use std::collections::{BTreeSet, HashMap, HashSet};

use ecolor::Color32;
use gpui::{AnyElement, ClickEvent, Context, Entity, FontWeight, Hsla, MouseButton, MouseDownEvent, Pixels, Point, ScrollHandle, SharedString, Subscription, Window, div, prelude::*, px};
use uuid::Uuid;

use super::panebar::{Entry as MenuEntry, Menu, PaneAction};
use super::trackforms::Form;
use super::{Glass, Page, Shared, Shell, with_alpha_hsla};
use crate::i18n::Strings;
use crate::track::{self, Billing, Item, Project, Quote, Status, Summary, Task, TrackFile, format_minutes as hm, show_day};
use crate::ui::colors::hsla;
use crate::ui::field::{Field, FieldEvent};
use crate::ui::icons::icon;
use crate::ui::noteedit::{NoteEditor, NoteEvent};

pub(super) const RED: Color32 = Color32::from_rgb(0xe0, 0x55, 0x55);
pub(super) const GREEN: Color32 = Color32::from_rgb(0x4c, 0xc2, 0x6a);
pub(super) const ORANGE: Color32 = Color32::from_rgb(0xe0, 0xa8, 0x3c);
const BLUE: Color32 = Color32::from_rgb(0x3d, 0x8b, 0xfd);
const PURPLE: Color32 = Color32::from_rgb(0x8b, 0x5c, 0xf6);

/// The tabs of a project's page.
#[derive(Default, PartialEq, Clone, Copy, Debug)]
pub(crate) enum Tab {
    #[default]
    Overview,
    Time,
    Quotes,
    Counters,
    /// The conversation with Claude Code, in the folder of the tied profile.
    Claude,
}

/// The time spent shown: when.
#[derive(Default, PartialEq, Clone, Copy, Debug)]
pub(crate) enum Period {
    #[default]
    All,
    Week,
    Month,
    LastMonth,
}

/// The profiles proposed to become projects: each one, picked or not, its client; shown by group of
/// the local profiles (a group ticked picks all its profiles, those of its sub-groups too).
pub(super) struct Import {
    pub rows: Vec<(Uuid, bool, String, String)>,
    pub sections: Vec<Section>,
}

/// A group of local profiles in the take-up window (or those in none).
pub(super) struct Section {
    /// Its name (None: the profiles in no group).
    pub name: Option<String>,
    pub depth: usize,
    /// Its own profiles (rows).
    pub own: Vec<usize>,
    /// Its profiles and those of its sub-groups: what its box ticks.
    pub all: Vec<usize>,
}

/// The tasks' table: shown instead of the projects' cards, its filters.
#[derive(Default)]
pub(super) struct TasksState {
    pub shown: bool,
    client: Option<String>,
    project: Option<String>,
    status: Option<Status>,
    /// The ones done with (finished, in production, cancelled) instead of those going on.
    archives: bool,
    /// The projects folded in the table, their tasks hidden (a click on their row).
    folded: HashSet<String>,
    /// The column filters (the table's heads): who asked, who worked on it, where it is ("" none); empty, all.
    cols: [BTreeSet<String>; 3],
}

/// What the page's clicks and menus ask.
#[derive(Clone)]
pub(crate) enum TrackAct {
    Select(Option<String>),
    NewProject,
    Import,
    Edit,
    OpenProfile(Uuid),
    Refresh,
    Tab(Tab),
    ShowTasks(bool),
    ShowArchived(bool),
    NewEntry { quote: Option<String>, item: Option<String> },
    EditEntry(String),
    DeleteEntry(String),
    NewQuote,
    EditQuote(String),
    CloseQuote(String, bool),
    DeleteQuote(String),
    NewCounter(Option<u64>),
    EditCounter(String),
    CloseCounter(String, bool),
    DeleteCounter(String),
    NewItem { quote: Option<String>, parent: Option<String> },
    EditItem(String),
    /// A planned task's state: its project, it, the state.
    SetStatus(String, String, Status),
    DeleteItem(String),
    Move(String, i64),
    ExportCsv,
    /// A file of something (`project`, `task:<id>`...): picked, opened, taken off.
    FilePick(String),
    FileOpen(TrackFile),
    FileDelete(String),
    Fold(String),
    Period(Period),
    Billing(Option<Billing>),
    Author(Option<String>),
    TasksClient(Option<String>),
    TasksProject(Option<String>),
    TasksArchives(bool),
    TasksStatus(Option<Status>),
    TasksFold(String),
    TasksFilter(usize, Option<String>),
    /// A task of the table opened: its project, it.
    OpenTask(String, String),
    NewTaskIn(String),
    /// What the windows ask (trackforms.rs).
    Form(super::trackforms::FormAct),
}

/// The page's parts in this window.
pub(super) struct TrackUi {
    pub tab: Tab,
    /// The window open (a project made or changed, time spent, a quote...).
    pub form: Option<Form>,
    pub form_error: Option<String>,
    period: Period,
    billing: Option<Billing>,
    author: Option<String>,
    /// Quotes and counters unfolded, planned tasks whose description is shown, long entries shown whole.
    pub open_quotes: HashSet<String>,
    open_items: HashSet<String>,
    open_entries: HashSet<String>,
    /// Something whose delete was clicked once (a second click deletes it).
    confirm: Option<String>,
    pub tasks: TasksState,
    /// The fields, by name: the searches, and those of the window open (`f-…`).
    pub fields: HashMap<String, (Entity<Field>, Subscription)>,
    /// The descriptions shown, by what they are (`entry:<id>`...).
    views: HashMap<String, (Entity<NoteEditor>, Subscription)>,
    /// The description being written in the window open.
    pub editor: Option<(Entity<NoteEditor>, Subscription)>,
    /// The calendar open under a day's field: the field, the month shown.
    pub picker: Option<(String, chrono::NaiveDate)>,
    pub scroll: ScrollHandle,
    pub chat: super::trackchat::ChatUi,
    /// Development (RONNIE_GPUI_TRACK): steps to take once the projects are read.
    debug: Option<String>,
}

pub(super) fn track(cx: &gpui::App) -> &super::trackdata::TrackData {
    &cx.global::<Shared>().track
}

// ---------------------------------------------------------------- colors, names

pub(super) fn env_name(env: &str) -> &'static str {
    match env {
        "local" => "Local",
        "dev" => "Dev",
        "test" => "Test",
        "prod" => "Prod",
        _ => "?",
    }
}

pub(super) fn env_color(env: &str, g: &Glass) -> Hsla {
    match env {
        "dev" => hsla(BLUE),
        "test" => hsla(ORANGE),
        "prod" => hsla(GREEN),
        _ => g.muted,
    }
}

pub(super) fn status_color(status: Status, g: &Glass) -> Hsla {
    match status {
        Status::Todo => g.muted,
        Status::Waiting => hsla(ORANGE),
        Status::Doing => hsla(BLUE),
        Status::Done => hsla(GREEN),
        Status::Live => hsla(PURPLE),
        Status::Cancelled => hsla(Color32::from_rgb(0x88, 0x88, 0x88)),
    }
}

pub(super) fn status_name(status: Status, t: &Strings) -> &'static str {
    match status {
        Status::Todo => t.track_status_todo,
        Status::Waiting => t.track_status_waiting,
        Status::Doing => t.track_status_doing,
        Status::Done => t.track_status_done,
        Status::Live => t.track_status_live,
        Status::Cancelled => t.track_status_cancelled,
    }
}

pub(super) fn billing_name(t: &Strings, billing: Billing) -> &'static str {
    match billing {
        Billing::Counter => t.track_bill_counter,
        Billing::Quote => t.track_bill_quote,
        Billing::Free => t.track_bill_free,
        Billing::Maintenance => t.track_bill_maintenance,
    }
}

pub(super) fn billing_color(cx: &gpui::App, billing: Billing) -> Hsla {
    let theme = &cx.global::<crate::ui::Look>().theme;
    match billing {
        Billing::Counter => hsla(theme.accent),
        Billing::Quote => hsla(theme.ansi[4]),
        Billing::Free => hsla(GREEN),
        Billing::Maintenance => hsla(theme.ansi[3]),
    }
}

/// A "#rrggbb" as a color.
pub(super) fn color_of(hex: Option<&str>) -> Option<Color32> {
    let hex = hex?.trim_start_matches('#');
    let v = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 6)?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

pub(super) fn hex_of(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// Minutes left on a counter, in its color: red once used up, orange near the end.
pub(super) fn left_color(g: &Glass, left: i64, of: u64) -> Hsla {
    if left <= 0 {
        hsla(RED)
    } else if (left as f64) < of as f64 * 0.15 {
        hsla(ORANGE)
    } else {
        g.muted
    }
}

/// A gauge's color: red once used up, orange near the end, the accent before.
fn left_color_bar(g: &Glass, left: i64, of: u64) -> Hsla {
    if left <= 0 {
        hsla(RED)
    } else if (left as f64) < of as f64 * 0.15 {
        hsla(ORANGE)
    } else {
        g.accent
    }
}

/// Hours as typed in a form, from minutes: "1h30".
pub(super) fn typed(minutes: u64) -> String {
    hm(minutes as i64).replace(' ', "").replace("min", "m")
}

fn month_of(day: &str) -> &str {
    day.get(..7).unwrap_or(day)
}

/// A day, short: « 17/09 » this year, « 17/09/25 » another.
fn short_day(d: &str) -> String {
    let today = track::today();
    match (d.get(..4), d.get(2..4), d.get(5..7), d.get(8..10)) {
        (Some(y), _, Some(m), Some(dd)) if today.get(..4) == Some(y) => format!("{dd}/{m}"),
        (_, Some(yy), Some(m), Some(dd)) => format!("{dd}/{m}/{yy}"),
        _ => d.to_owned(),
    }
}

/// The day of a moment (Unix milliseconds), short: « 19/11 ».
fn changed_day(ms: i64) -> String {
    use chrono::TimeZone as _;
    chrono::Local.timestamp_millis_opt(ms).single().map_or_else(String::new, |d| d.format("%d/%m").to_string())
}

/// A day said whole: "mardi 18 novembre 2026".
fn long_day(day: &str, t: &Strings) -> String {
    use chrono::Datelike as _;
    let Ok(d) = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d") else { return day.to_owned() };
    let days: Vec<&str> = t.track_weekdays.split('|').collect();
    let months: Vec<&str> = t.track_months.split('|').collect();
    let weekday = days.get(d.weekday().num_days_from_monday() as usize).copied().unwrap_or("");
    let month = months.get(d.month0() as usize).copied().unwrap_or("");
    let today = chrono::Local::now().date_naive();
    let prefix = if d == today {
        format!("{} · ", t.track_today_word)
    } else if d == today - chrono::Duration::days(1) {
        format!("{} · ", t.track_yesterday)
    } else {
        String::new()
    };
    format!("{prefix}{weekday} {} {month} {}", d.day(), d.year())
}

/// The first line of a Markdown text, its marks gone (a title for a list).
pub(super) fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let line = line.trim_start_matches('#').trim_start_matches(['-', '*', '+', '>']).trim();
    let line = line.strip_prefix("[ ]").or_else(|| line.strip_prefix("[x]")).unwrap_or(line).trim();
    line.replace("**", "").replace('`', "").replace("~~", "")
}

/// The files joined to `on` (`project`, `task:<id>`...), but the images shown in a description.
pub(super) fn files_of<'a>(p: &'a Project, on: &str) -> Vec<&'a TrackFile> {
    let shown: HashSet<&str> = std::iter::once(p.note.as_deref().unwrap_or(""))
        .chain(p.tasks.iter().map(|x| x.label.as_str()))
        .chain(p.quotes.iter().map(|x| x.note.as_deref().unwrap_or("")))
        .chain(p.items.iter().map(|x| x.body.as_deref().unwrap_or("")))
        .flat_map(crate::notes::md::image_sources)
        .filter_map(|src| src.strip_prefix(track::FILES_PREFIX))
        .collect();
    p.files.iter().filter(|f| f.on == on && !shown.contains(f.id.as_str())).collect()
}

/// The columns' widths: `fixed`, with the one at `flex` taking what is left of `room` (`min` at least).
fn widths(room: f32, mut fixed: Vec<f32>, flex: usize, min: f32) -> Vec<f32> {
    let others: f32 = fixed.iter().enumerate().filter(|(k, _)| *k != flex).map(|(_, w)| w).sum();
    fixed[flex] = (room - others - 4.0 - fixed.len() as f32).max(min);
    fixed
}

/// Each planned task of `quote` (or the project's own) in its order, sub-tasks under theirs, with its depth.
pub(super) fn walk_items<'a>(p: &'a Project, quote: Option<&str>) -> Vec<(&'a Item, usize)> {
    fn walk<'a>(p: &'a Project, quote: Option<&str>, parent: Option<&str>, depth: usize, out: &mut Vec<(&'a Item, usize)>) {
        for i in p.children(quote, parent) {
            out.push((i, depth));
            walk(p, quote, Some(&i.id), depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(p, quote, None, 0, &mut out);
    out
}

// ---------------------------------------------------------------- pieces

const CELL_PAD: f32 = 10.0;
const CELL_H: f32 = 38.0;
const HEAD_H: f32 = 34.0;

pub(super) fn text(size: f32, color: Hsla, s: impl Into<SharedString>) -> gpui::Div {
    div().text_size(px(size)).text_color(color).child(s.into())
}

/// One line, cut with an ellipsis.
pub(super) fn line(size: f32, color: Hsla, s: impl Into<SharedString>) -> gpui::Div {
    div().text_size(px(size)).text_color(color).whitespace_nowrap().overflow_hidden().text_ellipsis().child(s.into())
}

/// A small rounded label.
pub(super) fn chip(text: &str, color: Hsla) -> gpui::Div {
    div().flex_none().px(px(8.)).py(px(1.)).rounded(px(10.)).bg(with_alpha_hsla(color, 0.16)).text_size(px(11.5)).text_color(color).whitespace_nowrap().child(text.to_owned())
}

/// A bar: `fraction` of it filled.
pub(super) fn gauge(g: &Glass, fraction: f32, color: Hsla) -> gpui::Div {
    let f = fraction.clamp(0.0, 1.0);
    div().w_full().h(px(6.)).rounded(px(3.)).bg(g.hover).child(div().h_full().rounded(px(3.)).bg(color).w(gpui::relative(f)).when(f > 0.0, |d| d.min_w(px(6.))))
}

/// A card: the panel's color, a thin edge, round corners.
pub(super) fn card(g: &Glass) -> gpui::Div {
    div().p(px(16.)).rounded(px(12.)).bg(with_alpha_hsla(g.hover, (g.hover.a * 0.6).max(0.03))).border_1().border_color(g.edge).flex().flex_col()
}

pub(super) fn heading(g: &Glass, s: &str) -> gpui::Div {
    div().text_size(px(14.5)).font_weight(FontWeight::BOLD).text_color(g.text).child(s.to_owned())
}

pub(super) fn primary(g: &Glass, id: impl Into<gpui::ElementId>, label: &str) -> gpui::Stateful<gpui::Div> {
    div().id(id).h(px(28.)).px(px(12.)).rounded(px(6.)).flex().flex_none().items_center().cursor_pointer().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).bg(g.accent).text_color(g.on_accent).whitespace_nowrap().child(label.to_owned())
}

pub(super) fn quiet(g: &Glass, id: impl Into<gpui::ElementId>, label: &str) -> gpui::Stateful<gpui::Div> {
    div().id(id).h(px(28.)).px(px(12.)).rounded(px(6.)).flex().flex_none().items_center().cursor_pointer().text_size(px(12.5)).bg(g.hover).border_1().border_color(g.edge).hover(|s| s.bg(g.picked)).whitespace_nowrap().child(label.to_owned())
}

pub(super) fn link(id: impl Into<gpui::ElementId>, label: &str, color: Hsla) -> gpui::Stateful<gpui::Div> {
    div().id(id).flex_none().cursor_pointer().text_size(px(12.)).text_color(color).whitespace_nowrap().hover(|s| s.opacity(0.75)).child(label.to_owned())
}

/// A square button with an icon, lit under the pointer (`armed`: tinted, a second click does it).
fn icon_button(g: &Glass, id: impl Into<gpui::ElementId>, name: &'static str, color: Hsla, armed: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .size(px(30.))
        .flex_none()
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(armed, |d| d.bg(with_alpha_hsla(color, 0.16)))
        .hover(|s| s.bg(g.picked))
        .child(crate::ui::icons::icon(name, 16., color))
}

/// A list to pick from: its label and a chevron (the menu is opened by the caller).
pub(super) fn combo(g: &Glass, id: impl Into<gpui::ElementId>, label: &str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(28.))
        .px(px(10.))
        .rounded(px(6.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .cursor_pointer()
        .text_size(px(12.5))
        .bg(g.hover)
        .border_1()
        .border_color(g.edge)
        .hover(|s| s.bg(g.picked))
        .whitespace_nowrap()
        .child(label.to_owned())
        .child(icon("chevron-down", 11., g.muted))
}

/// A person's initial in a colored circle.
fn initial(name: &str, cx: &gpui::App) -> gpui::Div {
    let theme = &cx.global::<crate::ui::Look>().theme;
    let h = name.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    let color = hsla(theme.ansi[1 + (h % 6) as usize]);
    let letter = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    div().size(px(22.)).flex_none().rounded_full().bg(with_alpha_hsla(color, 0.85)).flex().items_center().justify_center().text_size(px(11.5)).text_color(hsla(theme.bg)).child(letter)
}

/// A table's cell `w` wide, padded; one line centered, numbers on the right.
fn cell(w: f32, right: bool) -> gpui::Div {
    div().w(px(w)).flex_none().min_h(px(CELL_H)).px(px(CELL_PAD)).flex().items_center().gap(px(6.)).overflow_hidden().when(right, |d| d.justify_end())
}

/// A table's frame, `w` wide: its rows in it.
fn table(g: &Glass, w: f32) -> gpui::Div {
    div().w(px(w)).flex_none().flex().flex_col().rounded(px(8.)).border_1().border_color(g.edge).overflow_hidden()
}

/// The heading row, its cells.
fn head_row(g: &Glass) -> gpui::Div {
    div().flex().min_h(px(HEAD_H)).bg(with_alpha_hsla(g.hover, (g.hover.a * 1.4).min(1.0))).border_b_1().border_color(g.edge)
}

/// A row, lit under the pointer, a line under it; its cells separated by lines.
fn body_row(g: &Glass, id: impl Into<gpui::ElementId>, cells: Vec<gpui::Div>) -> gpui::Stateful<gpui::Div> {
    let n = cells.len();
    let line = with_alpha_hsla(g.edge, (g.edge.a * 0.8).max(0.05));
    div().id(id).flex().border_b_1().border_color(line).hover(|s| s.bg(with_alpha_hsla(g.hover, g.hover.a * 0.8))).children(cells.into_iter().enumerate().map(move |(k, c)| c.when(k + 1 < n, |c| c.border_r_1().border_color(line))))
}

/// A band across a table (a project, a day): tinted `color`, a bar of it on the left.
fn band(g: &Glass, id: impl Into<gpui::ElementId>, color: Hsla) -> gpui::Stateful<gpui::Div> {
    div().id(id).flex().bg(with_alpha_hsla(color, 0.10)).border_l_3().border_color(color).border_b_1().border_color(g.edge)
}

/// A planned task's state as a colored pill (filled once started).
fn pill(status: Status, t: &Strings, g: &Glass) -> gpui::Div {
    let color = status_color(status, g);
    let filled = status != Status::Todo;
    div()
        .w(px(86.))
        .h(px(22.))
        .flex_none()
        .rounded(px(6.))
        .border_1()
        .border_color(color)
        .when(filled, |d| d.bg(color).text_color(gpui::white()))
        .when(!filled, |d| d.text_color(g.text))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.5))
        .cursor_pointer()
        .child(status_name(status, t))
}

/// The entries of a menu of states, for a task of `project`.
fn status_menu(p: &str, i: &Item, t: &Strings) -> Vec<MenuEntry> {
    Status::ALL.into_iter().map(|st| MenuEntry::Item { label: status_name(st, t).to_owned(), hint: String::new(), enabled: st != i.status, action: PaneAction::Track(TrackAct::SetStatus(p.to_owned(), i.id.clone(), st)), checked: Some(st == i.status), mono: false }).collect()
}

fn act_entry(label: &str, act: TrackAct) -> MenuEntry {
    MenuEntry::item_owned(label.to_owned(), PaneAction::Track(act))
}

fn pick_entry(label: &str, on: bool, act: TrackAct) -> MenuEntry {
    MenuEntry::Item { label: label.to_owned(), hint: String::new(), enabled: true, action: PaneAction::Track(act), checked: Some(on), mono: false }
}

impl Shell {
    pub(super) fn ensure_track_ui(&mut self, cx: &mut Context<Self>) {
        if self.track_ui.is_none() {
            self.track_ui = Some(TrackUi {
                tab: Tab::Overview,
                form: None,
                form_error: None,
                period: Period::All,
                billing: None,
                author: None,
                open_quotes: HashSet::new(),
                open_items: HashSet::new(),
                open_entries: HashSet::new(),
                confirm: None,
                tasks: TasksState::default(),
                fields: HashMap::new(),
                views: HashMap::new(),
                editor: None,
                picker: None,
                scroll: ScrollHandle::new(),
                chat: Default::default(),
                debug: None,
            });
        }
        let _ = cx;
    }

    /// The tracking page, in this window.
    pub(super) fn open_track(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Some(Page::Notes) {
            cx.global_mut::<Shared>().notes.flush();
        }
        self.ensure_track_ui(cx);
        self.page = Some(Page::Track);
        self.track_refresh(cx);
        window.focus(&self.focus);
        cx.notify();
    }

    pub(super) fn track_select(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_track_ui(cx);
        if id.is_some() && id != self.config.settings.track_selected
            && let Some(ui) = self.track_ui.as_mut()
        {
            ui.tab = Tab::Overview;
            ui.form = None;
            ui.open_quotes.clear();
            ui.open_items.clear();
            ui.open_entries.clear();
            ui.confirm = None;
            ui.views.clear();
            ui.scroll.set_offset(gpui::point(px(0.), px(0.)));
        }
        self.config.settings.track_selected = id;
        self.open_track(window, cx);
    }

    /// A field of the page (made once), its text kept.
    pub(super) fn track_field(&mut self, key: &str, placeholder: &str, cx: &mut Context<Self>) -> Entity<Field> {
        self.ensure_track_ui(cx);
        if let Some((f, _)) = self.track_ui.as_ref().and_then(|u| u.fields.get(key)) {
            return f.clone();
        }
        let field = cx.new(|cx| Field::new(placeholder.to_owned(), cx));
        let k = key.to_owned();
        let sub = cx.subscribe(&field, move |this: &mut Self, _, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit { .. } if k.starts_with("f-") => this.track_act_later(TrackAct::Form(super::trackforms::FormAct::Submit), cx),
            FieldEvent::Cancel if k.starts_with("f-") => this.track_act_later(TrackAct::Form(super::trackforms::FormAct::Cancel), cx),
            _ => cx.notify(),
        });
        if let Some(ui) = self.track_ui.as_mut() {
            ui.fields.insert(key.to_owned(), (field.clone(), sub));
        }
        field
    }

    /// The text of a field of the page.
    pub(super) fn track_text(&self, key: &str, cx: &gpui::App) -> String {
        self.track_ui.as_ref().and_then(|u| u.fields.get(key)).map(|(f, _)| f.read(cx).text().to_owned()).unwrap_or_default()
    }

    pub(super) fn track_set(&mut self, key: &str, text: &str, cx: &mut Context<Self>) {
        let f = self.track_field(key, "", cx);
        f.update(cx, |f, cx| {
            f.set_text(text, cx);
            let n = f.text().len();
            f.select_range(n..n);
        });
    }

    /// An act from a field's event: done at once (no window at hand: the shell's own).
    fn track_act_later(&mut self, act: TrackAct, cx: &mut Context<Self>) {
        self.track_pending.push(act);
        cx.notify();
    }

    /// Where the images of the descriptions come from.
    fn image_source(cx: &gpui::App) -> std::rc::Rc<dyn Fn(&str) -> Option<Vec<u8>>> {
        let images = track(cx).images.clone();
        std::rc::Rc::new(move |src: &str| images.lock().ok()?.get(src).cloned())
    }

    /// A description shown (`key` says what it is), its boxes ticked when `tickable` (the text changed then
    /// written by `on_tick`).
    pub(super) fn md_view(&mut self, key: String, text: &str, tickable: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_track_ui(cx);
        let exists = self.track_ui.as_ref().is_some_and(|u| u.views.contains_key(&key));
        if !exists {
            let t = self.config.settings.language.strings();
            let source = Self::image_source(cx);
            let editor = cx.new(|cx| {
                let mut e = NoteEditor::compact(cx, text, true, "");
                e.image_missing = t.notes_image_missing.into();
                e.image_source = Some(source);
                e
            });
            let k = key.clone();
            let sub = cx.subscribe_in(&editor, window, move |this: &mut Self, editor, ev: &NoteEvent, window, cx| match ev {
                NoteEvent::Changed => {
                    let text = editor.read(cx).text().to_owned();
                    this.track_ticked(&k, text, window, cx);
                }
                NoteEvent::Open(url) => {
                    if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:") {
                        crate::terminal::links::open(url);
                    }
                }
                _ => {}
            });
            if let Some(ui) = self.track_ui.as_mut() {
                ui.views.insert(key.clone(), (editor, sub));
            }
        }
        let editor = self.track_ui.as_ref().and_then(|u| u.views.get(&key)).map(|(e, _)| e.clone()).expect("made above");
        editor.update(cx, |e, cx| {
            if e.text() != text {
                e.set_text(text, false, cx);
            }
            e.tickable = tickable;
        });
        div().w_full().child(editor).into_any_element()
    }

    /// A box ticked in a description shown: the text written.
    fn track_ticked(&mut self, key: &str, text: String, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.config.settings.track_selected.clone() else { return };
        let Some((kind, what)) = key.split_once(':') else { return };
        let what = what.to_owned();
        match kind {
            "entry" => {
                let Some(x) = track(cx).projects.get(&id).and_then(|p| p.tasks.iter().find(|x| x.id == what)).cloned() else { return };
                let input = track::TaskInput { day: x.day.clone(), label: text, minutes: x.minutes, billing: x.billing, counter: x.counter.clone(), quote: x.quote.clone(), item: x.item.clone(), requester: x.requester.clone() };
                self.track_write(cx, move |c| c.update_task(&id, &what, &input));
            }
            "quote" => self.track_write(cx, move |c| c.update_quote(&id, &what, serde_json::json!({ "note": text }))),
            "item" => self.track_write(cx, move |c| c.update_item(&id, &what, serde_json::json!({ "body": text }))),
            _ => {}
        }
    }

    pub(super) fn track_menu(&mut self, at: Point<Pixels>, entries: Vec<MenuEntry>, cx: &mut Context<Self>) {
        self.menu = Some(Menu::new(at, entries));
        cx.notify();
    }

    /// A click that opens a menu, `entries` at the pointer.
    pub(super) fn menu_on(&self, entries: Vec<MenuEntry>, cx: &mut Context<Self>) -> impl Fn(&MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.track_menu(ev.position, entries.clone(), cx);
        })
    }

    pub(super) fn act_on(&self, act: TrackAct, cx: &mut Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.track_act(act.clone(), window, cx);
        })
    }

    /// Development: steps taken once the projects are read, comma separated — `tasks` (the tasks' table),
    /// `p<N>` (the N-th project), `time` `quotes` `counters` `claude` (a tab), `unfold` (every quote, counter and
    /// description open), `entry` `quote` `counter` `item` `settings` `new` `import` (a window).
    pub(super) fn track_steps(&mut self, steps: &str) {
        if let Some(ui) = self.track_ui.as_mut() {
            ui.debug = Some(steps.to_owned());
        }
    }

    fn track_debug(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(steps) = self.track_ui.as_ref().and_then(|u| u.debug.clone()) else { return };
        let d = track(cx);
        if !matches!(d.list, Some(Ok(_))) {
            return;
        }
        let shown = d.shown();
        if shown.iter().any(|s| !d.projects.contains_key(&s.id)) {
            return;
        }
        if let Some(ui) = self.track_ui.as_mut() {
            ui.debug = None;
        }
        for step in steps.split(',').map(str::trim) {
            let p = self.config.settings.track_selected.clone().and_then(|id| track(cx).projects.get(&id).cloned());
            match step {
                "all" => self.track_act(TrackAct::Select(None), window, cx),
                "tasks" => self.track_act(TrackAct::ShowTasks(true), window, cx),
                "time" => self.track_act(TrackAct::Tab(Tab::Time), window, cx),
                "quotes" => self.track_act(TrackAct::Tab(Tab::Quotes), window, cx),
                "counters" => self.track_act(TrackAct::Tab(Tab::Counters), window, cx),
                "claude" => self.track_act(TrackAct::Tab(Tab::Claude), window, cx),
                "unfold" => {
                    if let (Some(p), Some(ui)) = (p, self.track_ui.as_mut()) {
                        ui.open_quotes.extend(p.quotes.iter().filter(|q| q.closed.is_some()).map(|q| q.id.clone()).chain(p.counters.iter().map(|c| c.id.clone())));
                        ui.open_items.extend(p.items.iter().map(|i| i.id.clone()));
                    }
                }
                "entry" => self.track_act(TrackAct::NewEntry { quote: None, item: p.and_then(|p| p.items.first().map(|i| i.id.clone())) }, window, cx),
                "quote" => self.track_act(TrackAct::EditQuote(p.and_then(|p| p.quotes.first().map(|q| q.id.clone())).unwrap_or_default()), window, cx),
                "counter" => self.track_act(TrackAct::NewCounter(None), window, cx),
                "item" => self.track_act(TrackAct::EditItem(p.and_then(|p| p.items.first().map(|i| i.id.clone())).unwrap_or_default()), window, cx),
                "settings" => self.track_act(TrackAct::Edit, window, cx),
                "new" => self.track_act(TrackAct::NewProject, window, cx),
                "import" => self.track_act(TrackAct::Import, window, cx),
                // The entry window filled, then sent.
                "fill" => {
                    self.track_set("f-dur", "30m", cx);
                    if let Some((e, _)) = self.track_ui.as_ref().and_then(|u| u.editor.as_ref()) {
                        e.clone().update(cx, |e, cx| e.set_text("Essai depuis **GPUI**", true, cx));
                    }
                }
                "cal" => self.track_act(TrackAct::Form(super::trackforms::FormAct::Picker(Some("f-day".into()))), window, cx),
                "submit" => self.track_act(TrackAct::Form(super::trackforms::FormAct::Submit), window, cx),
                s if s.starts_with('p') => {
                    if let Some(sum) = s[1..].parse::<usize>().ok().and_then(|n| shown.get(n)) {
                        self.track_act(TrackAct::Select(Some(sum.id.clone())), window, cx);
                    }
                }
                _ => {}
            }
        }
    }

    /// The page: every project, or the one picked; the window open over it.
    pub(super) fn track_view(&mut self, g: &Glass, page_w: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_track_ui(cx);
        for act in std::mem::take(&mut self.track_pending) {
            self.track_act(act, window, cx);
        }
        self.track_debug(window, cx);
        let margin = if page_w > 900.0 { 40.0 } else { 18.0 };
        let width = page_w - 2.0 * margin - 10.0;
        let selected = self.config.settings.track_selected.clone().and_then(|id| track(cx).projects.get(&id).cloned());
        let body = match &selected {
            Some(p) => self.track_project(g, p, width, window, cx),
            None => self.track_overview(g, width, window, cx),
        };
        let form = self.track_form_view(g, selected.as_ref(), window, cx);
        div().relative().size_full().flex().flex_col().pt(px(22.)).px(px(margin)).pb(px(12.)).child(body).children(form).into_any_element()
    }

    /// Every project, as cards by client; or every task as one table.
    fn track_overview(&mut self, g: &Glass, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let find = self.track_field("find", t.track_find, cx);
        let d = track(cx);
        let busy = d.busy > 0;
        let archived = d.list.as_ref().and_then(|l| l.as_ref().ok()).is_some_and(|l| l.iter().any(|p| p.archived.is_some()));
        let show_archived = d.show_archived;
        let tasks_shown = self.track_ui.as_ref().is_some_and(|u| u.tasks.shown);
        let mut head = div().flex().items_center().gap(px(12.)).child(text(24., g.text, t.cat_track).font_weight(FontWeight::BOLD)).child(super::dbpage::field_box(g, find).w(px(220.)));
        head = head.child(div().flex_1().min_w_0());
        if archived {
            head = head.child(
                div()
                    .id("track-archived")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .child(super::dbpage::checkbox(g, show_archived, false))
                    .child(text(12., g.muted, t.track_show_archived))
                    .on_click(self.act_on(TrackAct::ShowArchived(!show_archived), cx)),
            );
        }
        head = head
            .child(if busy { text(13., g.muted, "⏳").into_any_element() } else { link("track-refresh", "⟳", g.muted).text_size(px(15.)).tooltip(super::tree::tooltip(t.track_refresh)).on_click(self.act_on(TrackAct::Refresh, cx)).into_any_element() })
            .child(quiet(g, "track-import", t.track_import_row).on_click(self.act_on(TrackAct::Import, cx)))
            .child(primary(g, "track-new", &format!("+  {}", t.track_new)).on_click(self.act_on(TrackAct::NewProject, cx)));
        let seg = super::forge::segmented(g, "track-view", &[(t.track_view_projects, !tasks_shown), (t.track_view_tasks, tasks_shown)], cx.listener(|this, k: &usize, window, cx| this.track_act(TrackAct::ShowTasks(*k == 1), window, cx)));
        let sub = div().flex().items_center().gap(px(10.)).mt(px(6.)).child(div().w(px(240.)).child(seg)).when(!tasks_shown, |d| d.child(line(12.5, with_alpha_hsla(g.muted, 0.85), t.track_intro).flex_1().min_w_0()));
        let top = div().flex().flex_col().flex_none().child(head).child(sub).pb(px(16.));

        let state = match &track(cx).list {
            None => Some(text(13., g.muted, format!("⏳  {}", t.track_loading)).into_any_element()),
            Some(Err(e)) => Some(div().flex().flex_col().gap(px(4.)).child(text(12.5, hsla(ORANGE), t.track_offline)).child(text(11., g.muted, e.clone())).into_any_element()),
            Some(Ok(_)) => None,
        };
        let body: AnyElement = if let Some(s) = state {
            s
        } else if tasks_shown {
            self.track_tasks(g, width, window, cx)
        } else {
            self.track_cards(g, width, cx)
        };
        let scroll = self.track_ui.as_ref().map(|u| u.scroll.clone()).unwrap_or_default();
        div().flex().flex_col().flex_1().min_h_0().child(top).child(div().id("track-scroll").flex_1().min_h_0().overflow_y_scroll().track_scroll(&scroll).child(body)).into_any_element()
    }

    /// The projects as cards in a grid filling the width (sorted by client, then name).
    fn track_cards(&mut self, g: &Glass, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let find = self.track_text("find", cx).trim().to_lowercase();
        let d = track(cx);
        let shown: Vec<Summary> = d.shown().into_iter().filter(|s| find.is_empty() || s.name.to_lowercase().contains(&find) || s.client.as_ref().is_some_and(|c| c.to_lowercase().contains(&find))).collect();
        let projects: HashMap<String, Project> = shown.iter().filter_map(|s| d.projects.get(&s.id).map(|p| (s.id.clone(), p.clone()))).collect();
        if shown.is_empty() {
            return card(g).child(text(13., g.muted, if find.is_empty() { t.track_none } else { t.track_none_found })).into_any_element();
        }
        let cols = ((width / 340.0).floor() as usize).clamp(1, 4);
        let gap = 14.0;
        let w = (width - gap * (cols - 1) as f32) / cols as f32;
        let today = track::today();
        let month = format!("{}01", today.get(..8).unwrap_or(""));
        let mut cards = Vec::new();
        for s in &shown {
            let p = projects.get(&s.id);
            let color = color_of(s.color.as_deref()).map(hsla).unwrap_or(g.accent);
            let mut c = div()
                .id(SharedString::from(format!("track-card-{}", s.id)))
                .w(px(w))
                .min_h(px(196.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .pl(px(18.))
                .pr(px(16.))
                .py(px(14.))
                .rounded(px(12.))
                .bg(with_alpha_hsla(g.hover, (g.hover.a * 0.6).max(0.03)))
                .border_1()
                .border_color(g.edge)
                .cursor_pointer()
                .hover(|st| st.border_color(with_alpha_hsla(g.accent, 0.6)))
                .on_click(self.act_on(TrackAct::Select(Some(s.id.clone())), cx));
            // Its client, its name.
            c = c.child(div().flex().items_center().gap(px(6.)).child(text(11., g.muted, s.client.as_deref().unwrap_or(t.track_no_client).to_uppercase()).font_weight(FontWeight::BOLD)).when(s.archived.is_some(), |d| d.child(chip(t.track_archived, g.muted))));
            c = c.child(div().flex().items_center().gap(px(8.)).child(div().size(px(10.)).flex_none().rounded_full().bg(color)).child(line(16., g.text, s.name.clone()).font_weight(FontWeight::BOLD)));
            // Its time: this month, all along.
            let month_spent: u64 = p.map_or(0, |p| p.tasks.iter().filter(|x| x.day.as_str() >= month.as_str()).map(|x| u64::from(x.minutes)).sum());
            c = c.child(
                div()
                    .mt(px(10.))
                    .flex()
                    .items_baseline()
                    .gap(px(6.))
                    .child(text(18., g.text, hm(month_spent as i64)))
                    .child(text(11.5, g.muted, t.track_month_word))
                    .child(div().w(px(6.)))
                    .child(text(13., g.muted, hm(s.spent as i64)))
                    .child(text(11.5, g.muted, t.track_in_all)),
            );
            // Its counter going on.
            match p.and_then(Project::current_counter) {
                Some(k) => {
                    let fraction = if k.minutes > 0 { k.used as f32 / k.minutes as f32 } else { 1.0 };
                    c = c.child(div().mt(px(4.)).child(gauge(g, fraction, left_color_bar(g, k.left(), k.minutes)))).child(line(11.5, left_color(g, k.left(), k.minutes), format!("{} · {}", k.label, t.track_counter_short.replace("{left}", &hm(k.left())).replace("{of}", &hm(k.minutes as i64)))));
                }
                None => c = c.child(text(11.5, with_alpha_hsla(g.muted, 0.7), t.track_no_counter).mt(px(4.))),
            }
            // Its tasks: going on, late, waiting; the next one due.
            if let Some(p) = p {
                let open: Vec<&Item> = p.items.iter().filter(|i| !i.status.closed()).collect();
                let count = |st: Status| open.iter().filter(|i| i.status == st).count();
                let late = open.iter().filter(|i| i.late(&today)).count();
                let mut chips = div().mt(px(8.)).flex().flex_wrap().gap(px(4.));
                if open.is_empty() {
                    chips = chips.child(text(11.5, g.muted, t.track_no_open_task));
                }
                for (n, label, col) in [(count(Status::Doing), t.track_status_doing, status_color(Status::Doing, g)), (count(Status::Todo), t.track_status_todo, g.muted), (count(Status::Waiting), t.track_status_waiting, status_color(Status::Waiting, g)), (late, t.track_late, hsla(RED))] {
                    if n > 0 {
                        chips = chips.child(chip(&format!("{n} {}", label.to_lowercase()), col));
                    }
                }
                c = c.child(chips);
                if let Some(next) = open.iter().filter(|i| i.due.is_some()).min_by_key(|i| i.due.clone()) {
                    let late = next.late(&today);
                    c = c.child(line(11.5, if late { hsla(RED) } else { g.muted }, format!("{} {} · {}", t.track_next_due, show_day(next.due.as_deref().unwrap_or("")), next.title)).mt(px(4.)));
                }
            }
            // When it last changed.
            c = c.child(div().flex_1().min_w_0()).child(text(11., with_alpha_hsla(g.muted, 0.8), t.track_changed_on.replace("{d}", &changed_day(s.updated))));
            cards.push(c);
        }
        div().flex().flex_wrap().gap(px(gap)).pb(px(20.)).children(cards).into_any_element()
    }

    /// Every task of every project as one table, by client then project: its dates, its time, how far, its
    /// state (changed with a click), who asked; filtered by client, project, state, words.
    fn track_tasks(&mut self, g: &Glass, width: f32, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let today = track::today();
        let find_field = self.track_field("tasks-find", t.track_find_task, cx);
        let words = self.track_text("tasks-find", cx).trim().to_lowercase();
        let d = track(cx);
        let mut projects: Vec<Project> = d.projects.values().filter(|p| d.show_archived || p.archived.is_none()).cloned().collect();
        projects.sort_by_key(|p| (p.client.clone().unwrap_or_default().to_lowercase(), p.name.to_lowercase()));
        let clients: BTreeSet<String> = projects.iter().filter_map(|p| p.client.clone()).collect();
        let Some(ui) = self.track_ui.as_ref() else { return div().into_any_element() };
        let f = &ui.tasks;

        // The filters on the left, the search and « + Nouvelle tâche » on the right.
        let mut client_menu = vec![pick_entry(t.track_all_clients, f.client.is_none(), TrackAct::TasksClient(None))];
        client_menu.extend(clients.iter().map(|c| pick_entry(c, f.client.as_deref() == Some(c.as_str()), TrackAct::TasksClient(Some(c.clone())))));
        let in_client: Vec<&Project> = projects.iter().filter(|p| f.client.is_none() || p.client == f.client).collect();
        let chosen = f.project.as_ref().and_then(|id| in_client.iter().find(|p| &p.id == id)).map_or(t.track_all_projects.to_owned(), |p| p.name.clone());
        let mut project_menu = vec![pick_entry(t.track_all_projects, f.project.is_none(), TrackAct::TasksProject(None))];
        project_menu.extend(in_client.iter().map(|p| pick_entry(&p.name, f.project.as_deref() == Some(p.id.as_str()), TrackAct::TasksProject(Some(p.id.clone())))));
        let mut status_entries = vec![pick_entry(t.track_all_statuses, f.status.is_none(), TrackAct::TasksStatus(None))];
        status_entries.extend(Status::ALL.into_iter().filter(|s| s.closed() == f.archives).map(|st| pick_entry(status_name(st, t), f.status == Some(st), TrackAct::TasksStatus(Some(st)))));
        let writable: Vec<&Project> = projects.iter().filter(|p| p.role.manages()).collect();
        let mut new_menu = vec![MenuEntry::Note(t.track_new_task_in.to_owned())];
        new_menu.extend(writable.iter().map(|p| act_entry(&p.client.as_ref().map_or(p.name.clone(), |c| format!("{c} · {}", p.name)), TrackAct::NewTaskIn(p.id.clone()))));
        let archives = f.archives;
        let bar = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(28.))
            .child(combo(g, "tasks-client", f.client.as_deref().unwrap_or(t.track_all_clients)).on_mouse_down(MouseButton::Left, self.menu_on(client_menu, cx)))
            .child(combo(g, "tasks-project", &chosen).on_mouse_down(MouseButton::Left, self.menu_on(project_menu, cx)))
            .child(div().w(px(200.)).child(super::forge::segmented(g, "tasks-archives", &[(t.track_going_on, !archives), (t.track_archives, archives)], cx.listener(|this, k: &usize, window, cx| this.track_act(TrackAct::TasksArchives(*k == 1), window, cx)))))
            .child(combo(g, "tasks-status", f.status.map_or(t.track_all_statuses, |s| status_name(s, t))).on_mouse_down(MouseButton::Left, self.menu_on(status_entries, cx)))
            .child(div().flex_1().min_w_0())
            .child(super::dbpage::field_box(g, find_field).w(px(220.)))
            .when(!writable.is_empty(), |d| d.child(link("tasks-new", &format!("+  {}", t.track_new_item), g.accent).text_size(px(13.)).on_mouse_down(MouseButton::Left, self.menu_on(new_menu, cx))));

        // The rows: each project's tasks in their order (sub-tasks under theirs), those kept by the filters.
        let keep = |p: &Project, i: &Item| {
            i.status.closed() == f.archives
                && f.status.is_none_or(|s| s == i.status)
                && f.client.as_ref().is_none_or(|c| p.client.as_ref() == Some(c))
                && f.project.as_ref().is_none_or(|id| &p.id == id)
                && (words.is_empty() || [Some(&i.title), i.requester.as_ref(), i.comment.as_ref(), Some(&p.name)].into_iter().flatten().any(|s| s.to_lowercase().contains(&words)))
        };
        let values = |p: &Project, i: &Item| -> [Vec<String>; 3] {
            [
                vec![i.requester.clone().unwrap_or_default()],
                {
                    let w = p.workers(&i.id);
                    if w.is_empty() { vec![String::new()] } else { w }
                },
                vec![i.env.clone().unwrap_or_default()],
            ]
        };
        let mut choices: [BTreeSet<String>; 3] = Default::default();
        let mut groups: Vec<(&Project, Vec<(&Item, usize)>)> = Vec::new();
        for p in &projects {
            let mut all = walk_items(p, None);
            for q in &p.quotes {
                all.extend(walk_items(p, Some(&q.id)));
            }
            let rows: Vec<(&Item, usize)> = all
                .into_iter()
                .filter(|(i, _)| keep(p, i))
                .filter(|(i, _)| {
                    let v = values(p, i);
                    for (k, vs) in v.iter().enumerate() {
                        choices[k].extend(vs.iter().cloned());
                    }
                    v.iter().zip(&f.cols).all(|(vs, chosen)| chosen.is_empty() || vs.iter().any(|x| chosen.contains(x)))
                })
                .collect();
            if !rows.is_empty() {
                groups.push((p, rows));
            }
        }
        let mut out = div().flex().flex_col().gap(px(12.)).pb(px(20.)).child(bar);
        if groups.is_empty() {
            out = out.child(card(g).child(text(12.5, g.muted, t.track_no_planned)));
        }
        // Tâche, État, Demandeur, Traité par, Demande, Fin prévue, Fin réelle, Env., Estimé, Passé, %.
        const RIGHT: [bool; 11] = [false, false, false, false, false, false, false, false, true, true, true];
        let w = widths(width, vec![0.0, 112.0, 104.0, 112.0, 80.0, 88.0, 86.0, 74.0, 76.0, 76.0, 58.0], 0, 220.0);
        let table_w: f32 = w.iter().sum();
        let heads = [t.track_task_col, t.track_status, t.track_requester, t.track_worked_by, t.track_requested, t.track_due, t.track_finished, t.track_env_short, t.track_estimate_short, t.track_spent_short, "%"];
        let mut tb = table(g, table_w);
        let mut hr = head_row(g);
        for (k, h) in heads.iter().enumerate() {
            // Who asked, who worked, where: a filter, its values ticked in a menu.
            let col = match k {
                2 => Some(0),
                3 => Some(1),
                7 => Some(2),
                _ => None,
            };
            let c = cell(w[k], RIGHT[k]).min_h(px(HEAD_H));
            hr = hr.child(match col {
                None => c.child(text(13., g.muted, *h).font_weight(FontWeight::BOLD)),
                Some(ci) => {
                    let on = !f.cols[ci].is_empty();
                    let mut entries = vec![MenuEntry::Item { label: t.track_col_all.to_owned(), hint: String::new(), enabled: on, action: PaneAction::Track(TrackAct::TasksFilter(ci, None)), checked: None, mono: false }, MenuEntry::Separator];
                    for v in &choices[ci] {
                        let name = if v.is_empty() { "—".to_owned() } else if ci == 2 { env_name(v).to_owned() } else { v.clone() };
                        entries.push(pick_entry(&name, f.cols[ci].contains(v), TrackAct::TasksFilter(ci, Some(v.clone()))));
                    }
                    c.child(
                        div()
                            .id(("tasks-col", k))
                            .cursor_pointer()
                            .text_size(px(13.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(if on { g.accent } else { g.muted })
                            .child(format!("{h}  {}", if on { "●" } else { "▾" }))
                            .on_mouse_down(MouseButton::Left, self.menu_on(entries, cx)),
                    )
                }
            });
        }
        tb = tb.child(hr);
        let muted = |s: &str| text(12.5, g.muted, s.to_owned());
        let plain = |s: String| line(12.5, g.text, s);
        for (p, rows) in &groups {
            // The project: a band, its client and name, its time together; a click folds its tasks.
            let (est, spent) = rows.iter().filter(|(_, d)| *d == 0).fold((0u64, 0u64), |(e, s), (i, _)| {
                let r = p.rollup(i);
                (e + r.estimate, s + r.spent)
            });
            let color = color_of(p.color.as_deref()).map(hsla).unwrap_or(g.accent);
            let shut = f.folded.contains(&p.id);
            let mut b = band(g, SharedString::from(format!("tasks-band-{}", p.id)), color).cursor_pointer().on_click(self.act_on(TrackAct::TasksFold(p.id.clone()), cx));
            let mut name = cell(w[0], false).child(muted(if shut { "▸" } else { "▾" }));
            if let Some(c) = &p.client {
                name = name.child(text(13., g.muted, c.clone())).child(muted("›"));
            }
            b = b.child(name.child(line(13., g.text, p.name.clone()).font_weight(FontWeight::BOLD)));
            for (k, wk) in w.iter().enumerate().skip(1) {
                let c = cell(*wk, RIGHT[k]);
                b = b.child(match k {
                    8 if est > 0 => c.child(plain(hm(est as i64)).font_weight(FontWeight::BOLD)),
                    9 if spent > 0 => c.child(plain(hm(spent as i64)).font_weight(FontWeight::BOLD)),
                    _ => c,
                });
            }
            tb = tb.child(b);
            if shut {
                continue;
            }
            for (i, depth) in rows {
                let r = p.rollup(i);
                let late = i.late(&today);
                let workers = p.workers(&i.id);
                let title = div()
                    .id(SharedString::from(format!("tasks-title-{}", i.id)))
                    .flex_1()
                    .min_w_0()
                    .ml(px(*depth as f32 * 18.))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .cursor_pointer()
                    .text_size(px(13.))
                    .text_color(if i.status.closed() { g.muted } else { g.text })
                    .child(if *depth > 0 { format!("↳ {}", i.title) } else { i.title.clone() })
                    .when_some(i.comment.clone(), |d, c| d.child(div().text_size(px(12.)).italic().text_color(g.muted).child(format!("  ·  {c}"))))
                    .tooltip(super::tree::tooltip(format!("{}{}", i.title, i.comment.as_ref().map(|c| format!("\n{c}")).unwrap_or_default())))
                    .on_click(self.act_on(TrackAct::OpenTask(p.id.clone(), i.id.clone()), cx));
                let title = div().flex().min_w_0().flex_1().child(title);
                let status = if p.role.writes() {
                    div().id(SharedString::from(format!("tasks-st-{}", i.id))).child(pill(i.status, t, g)).on_mouse_down(MouseButton::Left, self.menu_on(status_menu(&p.id, i, t), cx)).into_any_element()
                } else {
                    pill(i.status, t, g).cursor_default().into_any_element()
                };
                let cells = vec![
                    cell(w[0], false).child(title),
                    cell(w[1], false).child(status),
                    cell(w[2], false).child(i.requester.clone().map_or_else(|| muted("—"), plain)),
                    cell(w[3], false).child(if workers.is_empty() { muted("—") } else { plain(workers.join(", ")) }),
                    cell(w[4], false).child(i.requested.as_deref().map_or_else(|| muted("—"), |d| plain(short_day(d)))),
                    cell(w[5], false).child(i.due.as_deref().map_or_else(|| muted("—"), |d| plain(short_day(d)).text_color(if late { hsla(RED) } else { g.text }))),
                    cell(w[6], false).child(i.finished.as_deref().map_or_else(|| muted("—"), |d| plain(short_day(d)))),
                    cell(w[7], false).child(i.env.as_deref().map_or_else(|| muted("—"), |e| chip(env_name(e), env_color(e, g)))),
                    cell(w[8], true).child(if r.estimate > 0 { plain(hm(r.estimate as i64)) } else { muted("—") }),
                    cell(w[9], true).child(if r.spent > 0 { plain(hm(r.spent as i64)).text_color(if r.estimate > 0 && r.spent > r.estimate { hsla(RED) } else { g.text }) } else { muted("—") }),
                    cell(w[10], true).child(i.progress().map_or_else(|| muted("—"), |v| plain(format!("{v} %")))),
                ];
                tb = tb.child(body_row(g, SharedString::from(format!("tasks-row-{}", i.id)), cells));
            }
        }
        if !groups.is_empty() {
            out = out.child(if table_w <= width + 0.5 { tb.into_any_element() } else { div().id("tasks-table").overflow_x_scroll().pb(px(14.)).child(tb).into_any_element() });
        }
        out.into_any_element()
    }

    /// One project: its head, its tabs.
    fn track_project(&mut self, g: &Glass, p: &Project, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // The images its descriptions show, read once.
        let texts: Vec<String> = std::iter::once(p.note.clone().unwrap_or_default()).chain(p.tasks.iter().map(|x| x.label.clone())).chain(p.quotes.iter().map(|x| x.note.clone().unwrap_or_default())).chain(p.items.iter().map(|x| x.body.clone().unwrap_or_default())).collect();
        for text in &texts {
            self.track_want_images(&p.id, text, cx);
        }
        let t = self.config.settings.language.strings();
        let profile = self.config.settings.track_profiles.get(&p.id).copied().filter(|id| self.config.profiles.iter().any(|x| x.id == *id));
        let busy = track(cx).busy > 0;
        let running = track(cx).chat.is_running(&p.id);
        let tab = self.track_ui.as_ref().map_or(Tab::Overview, |u| u.tab);

        // The way back, the project's name, its actions.
        let back = div().flex().items_center().gap(px(8.)).child(link("track-back", &format!("‹  {}", t.cat_track), g.muted).on_click(self.act_on(TrackAct::Select(None), cx))).when_some(p.client.clone(), |d, c| d.child(text(12., g.muted, format!("/  {c}"))));
        let mut title = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .mt(px(4.))
            .child(div().size(px(14.)).flex_none().rounded_full().bg(color_of(p.color.as_deref()).map(hsla).unwrap_or(g.accent)))
            .child(text(24., g.text, p.name.clone()).font_weight(FontWeight::BOLD))
            .when(p.archived.is_some(), |d| d.child(chip(t.track_archived, hsla(ORANGE))))
            .child(div().flex_1().min_w_0());
        if busy {
            title = title.child(text(13., g.muted, "⏳"));
        }
        if let Some(profile) = profile {
            title = title.child(quiet(g, "track-open-tab", t.track_open_tab).on_click(self.act_on(TrackAct::OpenProfile(profile), cx)));
        }
        title = title.child(quiet(g, "track-settings", &format!("⚙  {}", t.track_settings)).on_click(self.act_on(TrackAct::Edit, cx)));
        if p.role.writes() {
            title = title.child(primary(g, "track-log", &format!("+  {}", t.track_log_time)).on_click(self.act_on(TrackAct::NewEntry { quote: None, item: None }, cx)));
        }
        // The tabs, underlined.
        let tabs = [
            (Tab::Overview, t.track_tab_overview.to_owned()),
            (Tab::Time, format!("{}  {}", t.track_tab_time, p.tasks.len())),
            (Tab::Quotes, format!("{}  {}", t.track_tab_quotes, p.quotes.len())),
            (Tab::Counters, format!("{}  {}", t.track_tab_counters, p.counters.len())),
            (Tab::Claude, if running { "Claude  ●".to_owned() } else { "Claude".to_owned() }),
        ];
        let bar = div().flex().gap(px(22.)).mt(px(14.)).border_b_1().border_color(g.edge).children(tabs.into_iter().map(|(k, label)| {
            let on = k == tab;
            div()
                .id(SharedString::from(format!("track-tab-{k:?}")))
                .pb(px(8.))
                .cursor_pointer()
                .text_size(px(13.5))
                .text_color(if on { g.text } else { g.muted })
                .when(on, |d| d.font_weight(FontWeight::BOLD).border_b_2().border_color(g.accent))
                .hover(|s| s.text_color(g.text))
                .child(label)
                .on_click(self.act_on(TrackAct::Tab(k), cx))
        }));
        let top = div().flex().flex_col().flex_none().child(back).child(title).child(bar).pb(px(18.));
        let body: AnyElement = if tab == Tab::Claude {
            self.track_chat_view(g, p, width, window, cx)
        } else {
            let inner = match tab {
                Tab::Overview => self.track_tab_overview(g, p, width, window, cx),
                Tab::Time => self.track_tab_time(g, p, width, window, cx),
                Tab::Quotes => self.track_tab_quotes(g, p, width, window, cx),
                _ => self.track_tab_counters(g, p, width, cx),
            };
            let scroll = self.track_ui.as_ref().map(|u| u.scroll.clone()).unwrap_or_default();
            div().id(SharedString::from(format!("track-project-{tab:?}"))).flex_1().min_h_0().overflow_y_scroll().track_scroll(&scroll).child(div().pb(px(30.)).child(inner)).into_any_element()
        };
        div().flex().flex_col().flex_1().min_h_0().child(top).child(body).into_any_element()
    }

    /// What a time entry is charged to, said (the counter's or quote's name).
    fn track_charged(&self, p: &Project, task: &Task) -> String {
        let t = self.config.settings.language.strings();
        match task.billing {
            Billing::Counter => task.counter.as_ref().and_then(|c| p.counters.iter().find(|x| &x.id == c)).map_or(t.track_bill_counter.to_owned(), |c| c.label.clone()),
            Billing::Quote => task.quote.as_ref().and_then(|q| p.quotes.iter().find(|x| &x.id == q)).map_or(t.track_bill_quote.to_owned(), |q| format!("{} {}", t.track_bill_quote, q.number.clone().unwrap_or(q.label.clone()))),
            b => billing_name(t, b).to_owned(),
        }
    }

    /// A banner: the counter used up, a new one proposed (to whoever manages).
    fn track_spent_banner(&self, g: &Glass, p: &Project, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.config.settings.language.strings();
        if !(p.role.manages() && p.counters_spent()) {
            return None;
        }
        let last = p.counters.iter().rev().find(|c| c.closed.is_none()).or(p.counters.last())?;
        Some(
            div()
                .mb(px(14.))
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(10.))
                .bg(with_alpha_hsla(hsla(RED), 0.12))
                .border_1()
                .border_color(with_alpha_hsla(hsla(RED), 0.45))
                .child(text(15., hsla(RED), "⚠"))
                .child(text(12.5, g.text, t.track_spent_up.replace("{name}", &last.label).replace("{h}", &hm(last.left()))).flex_1().min_w_0())
                .child(primary(g, "track-banner-new", &t.track_new_counter_of.replace("{h}", &hm(last.minutes as i64))).on_click(self.act_on(TrackAct::NewCounter(Some(last.minutes)), cx)))
                .into_any_element(),
        )
    }

    /// A card's files and its « Joindre » (when `add`).
    pub(super) fn track_files_row(&self, g: &Glass, files: &[&TrackFile], manages: bool, add: Option<String>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.config.settings.language.strings();
        if files.is_empty() && add.is_none() {
            return None;
        }
        let mut row = div().mt(px(6.)).flex().flex_wrap().items_center().gap(px(4.));
        for f in files {
            row = row.child(
                div()
                    .id(SharedString::from(format!("file-{}", f.id)))
                    .px(px(10.))
                    .py(px(3.))
                    .rounded(px(10.))
                    .bg(g.hover)
                    .border_1()
                    .border_color(g.edge)
                    .cursor_pointer()
                    .hover(|s| s.bg(g.picked))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(12.))
                    .child(icon("paperclip", 11., g.muted))
                    .child(format!("{}  ·  {}", f.name, track::size_text(f.size)))
                    .tooltip(super::tree::tooltip(t.track_file_open))
                    .on_click(self.act_on(TrackAct::FileOpen((*f).clone()), cx)),
            );
            if manages || f.mine {
                row = row.child(link(SharedString::from(format!("file-x-{}", f.id)), "✕", g.muted).text_size(px(11.)).tooltip(super::tree::tooltip(t.track_file_delete)).on_click(self.act_on(TrackAct::FileDelete(f.id.clone()), cx)));
            }
            row = row.child(div().w(px(6.)));
        }
        if let Some(on) = add {
            row = row.child(div().id(SharedString::from(format!("attach-{on}"))).px(px(10.)).py(px(3.)).rounded(px(10.)).cursor_pointer().text_size(px(12.)).text_color(g.accent).hover(|s| s.bg(g.hover)).child(t.track_attach).on_click(self.act_on(TrackAct::FilePick(on), cx)));
        }
        Some(row.into_any_element())
    }

    fn track_tab_overview(&mut self, g: &Glass, p: &Project, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let mut out = div().flex().flex_col();
        if let Some(b) = self.track_spent_banner(g, p, cx) {
            out = out.child(b);
        }
        let total: i64 = p.tasks.iter().map(|x| x.minutes as i64).sum();
        let this_month = track::today();
        let month: i64 = p.tasks.iter().filter(|x| month_of(&x.day) == month_of(&this_month)).map(|x| x.minutes as i64).sum();
        let open_quotes: Vec<&Quote> = p.quotes.iter().filter(|q| q.closed.is_none()).collect();
        let quote_roll = open_quotes.iter().fold((0u64, 0u64), |(e, s), q| {
            let r = p.quote_rollup(q);
            (e + r.estimate, s + r.spent)
        });
        // The figures.
        let cols = if width > 760.0 { 4 } else { 2 };
        let gap = 12.0;
        let w = (width - gap * (cols - 1) as f32) / cols as f32;
        let current = p.current_counter();
        let tiles: Vec<(String, String, String, Hsla, Option<f32>)> = vec![
            (t.track_total.to_owned(), hm(total), t.track_tasks_n.replace("{n}", &p.tasks.len().to_string()), g.text, None),
            (t.track_this_month.to_owned(), hm(month), String::new(), g.text, None),
            match current {
                Some(c) => (t.track_current_counter.to_owned(), hm(c.left()), format!("{} · {}", c.label, t.track_of.replace("{h}", &hm(c.minutes as i64))), if c.left() <= 0 { hsla(RED) } else { g.text }, Some(if c.minutes > 0 { c.used as f32 / c.minutes as f32 } else { 1.0 })),
                None => (t.track_current_counter.to_owned(), "—".into(), t.track_no_counter.into(), g.muted, None),
            },
            (
                t.track_open_quotes.to_owned(),
                if open_quotes.is_empty() { "—".into() } else { format!("{} / {}", hm(quote_roll.1 as i64), hm(quote_roll.0 as i64)) },
                t.track_quotes_n.replace("{n}", &open_quotes.len().to_string()),
                g.text,
                (quote_roll.0 > 0).then(|| quote_roll.1 as f32 / quote_roll.0 as f32),
            ),
        ];
        out = out.child(div().flex().flex_wrap().gap(px(gap)).children(tiles.into_iter().map(|(title, value, sub, color, fraction)| {
            card(g)
                .w(px(w))
                .child(text(11.5, g.muted, title))
                .child(text(22., color, value).mt(px(2.)))
                .child(match fraction {
                    Some(f) => div().mt(px(4.)).mb(px(2.)).child(gauge(g, f, if f > 1.0 { hsla(RED) } else { g.accent })),
                    None => div().h(px(10.)),
                })
                .child(line(11.5, with_alpha_hsla(g.muted, 0.85), if sub.is_empty() { " ".to_owned() } else { sub }))
        })));

        // The last entries on the left; how the time splits and the quotes on the right.
        let wide = width > 760.0;
        let left_w = if wide { width * 0.58 } else { width };
        let right_w = if wide { width - left_w - gap } else { width };
        let mut left = card(g).w(px(left_w)).child(div().flex().items_center().child(heading(g, t.track_last_entries)).child(div().flex_1().min_w_0()).when(!p.tasks.is_empty(), |d| d.child(link("track-see-all", &format!("{}  ›", t.track_see_all), g.accent).on_click(self.act_on(TrackAct::Tab(Tab::Time), cx)))));
        left = left.child(div().h(px(8.)));
        if p.tasks.is_empty() {
            left = left.child(text(12.5, g.muted, t.track_no_tasks));
        }
        for task in p.tasks.iter().take(6) {
            left = left.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .mb(px(6.))
                    .child(div().w(px(54.)).flex_none().text_size(px(13.)).font_weight(FontWeight::BOLD).text_color(g.text).child(hm(task.minutes as i64)))
                    .child(div().flex().flex_col().min_w_0().flex_1().child(line(12.5, g.text, first_line(&task.label))).child(line(11., g.muted, format!("{}  ·  {}  ·  {}", show_day(&task.day), self.track_charged(p, task), task.author.as_deref().unwrap_or("?"))))),
            );
        }
        let total_f = total.max(1) as f32;
        let mut right = card(g).w(px(right_w)).child(heading(g, t.track_split)).child(div().h(px(8.)));
        for b in Billing::ALL {
            let m = p.by_billing(b);
            right = right.child(div().flex().items_center().gap(px(8.)).mb(px(4.)).child(div().w(px(96.)).flex_none().text_size(px(12.)).text_color(g.muted).child(billing_name(t, b))).child(div().flex_1().child(gauge(g, m as f32 / total_f, billing_color(cx, b)))).child(div().w(px(60.)).flex_none().text_size(px(12.)).text_color(g.text).child(hm(m as i64))));
        }
        if !open_quotes.is_empty() {
            let blue = hsla(cx.global::<crate::ui::Look>().theme.ansi[4]);
            right = right.child(div().h(px(12.))).child(heading(g, t.track_tab_quotes)).child(div().h(px(6.)));
            for q in &open_quotes {
                let r = p.quote_rollup(q);
                let f = if r.estimate > 0 { r.spent as f32 / r.estimate as f32 } else { 0.0 };
                right = right.child(line(12.5, g.text, q.title())).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .mb(px(4.))
                        .child(div().flex_1().child(gauge(g, f, if f > 1.0 { hsla(RED) } else { blue })))
                        .child(text(11.5, g.muted, format!("{} / {}", hm(r.spent as i64), if r.estimate > 0 { hm(r.estimate as i64) } else { "—".into() }))),
                );
            }
        }
        out = out.child(div().mt(px(gap + 6.)).flex().gap(px(gap)).when(!wide, |d| d.flex_col()).items_start().child(left).child(right));

        // The project's note.
        let note = match p.note.as_deref().filter(|n| !n.trim().is_empty()) {
            Some(n) => self.md_view(format!("note:{}", p.id), n, false, window, cx),
            None => text(12.5, g.muted, t.track_note_empty).into_any_element(),
        };
        out = out.child(card(g).mt(px(gap)).child(div().flex().items_center().child(heading(g, t.track_note)).child(div().flex_1().min_w_0()).when(p.role.manages(), |d| d.child(link("track-note-edit", t.track_edit, g.accent).on_click(self.act_on(TrackAct::Edit, cx))))).child(div().mt(px(6.)).child(note)));
        // The project's documents (a contract, a specification...).
        let files = files_of(p, "project");
        let row = self.track_files_row(g, &files, p.role.manages(), p.role.writes().then(|| "project".to_owned()), cx);
        out = out.child(card(g).mt(px(gap)).child(heading(g, t.track_documents)).children(row));
        out.into_any_element()
    }

    /// The entries the filters keep.
    pub(super) fn track_filtered<'a>(&self, p: &'a Project, cx: &gpui::App) -> Vec<&'a Task> {
        use chrono::Datelike as _;
        let Some(s) = self.track_ui.as_ref() else { return Vec::new() };
        let today = chrono::Local::now().date_naive();
        let (from, to): (String, String) = match s.period {
            Period::All => (String::new(), "9999".into()),
            Period::Week => ((today - chrono::Duration::days(today.weekday().num_days_from_monday() as i64)).format("%Y-%m-%d").to_string(), "9999".into()),
            Period::Month => (today.format("%Y-%m-01").to_string(), "9999".into()),
            Period::LastMonth => {
                let first = today.with_day(1).unwrap_or(today);
                let last_month = first - chrono::Duration::days(1);
                (last_month.format("%Y-%m-01").to_string(), first.format("%Y-%m-%d").to_string())
            }
        };
        let search = self.track_text("search", cx).trim().to_lowercase();
        p.tasks
            .iter()
            .filter(|x| x.day.as_str() >= from.as_str() && x.day.as_str() < to.as_str())
            .filter(|x| s.billing.is_none_or(|b| x.billing == b))
            .filter(|x| s.author.as_ref().is_none_or(|a| x.author.as_ref() == Some(a)))
            .filter(|x| search.is_empty() || x.label.to_lowercase().contains(&search) || x.requester.as_ref().is_some_and(|r| r.to_lowercase().contains(&search)) || x.item.as_ref().is_some_and(|i| p.item_path(i).to_lowercase().contains(&search)))
            .collect()
    }

    fn track_tab_time(&mut self, g: &Glass, p: &Project, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let mut out = div().flex().flex_col();
        if let Some(b) = self.track_spent_banner(g, p, cx) {
            out = out.child(b);
        }
        // The filters.
        let search = self.track_field("search", &format!("🔍  {}", t.track_search), cx);
        let authors: Vec<String> = p.tasks.iter().filter_map(|x| x.author.clone()).collect::<BTreeSet<_>>().into_iter().collect();
        let Some(s) = self.track_ui.as_ref() else { return out.into_any_element() };
        let period = |v: Period| match v {
            Period::All => t.track_period_all,
            Period::Week => t.track_period_week,
            Period::Month => t.track_period_month,
            Period::LastMonth => t.track_period_last_month,
        };
        let period_menu: Vec<MenuEntry> = [Period::All, Period::Week, Period::Month, Period::LastMonth].into_iter().map(|v| pick_entry(period(v), s.period == v, TrackAct::Period(v))).collect();
        let mut billing_menu = vec![pick_entry(t.track_filter_all, s.billing.is_none(), TrackAct::Billing(None))];
        billing_menu.extend(Billing::ALL.into_iter().map(|b| pick_entry(billing_name(t, b), s.billing == Some(b), TrackAct::Billing(Some(b)))));
        let mut author_menu = vec![pick_entry(t.track_everyone, s.author.is_none(), TrackAct::Author(None))];
        author_menu.extend(authors.iter().map(|a| pick_entry(a, s.author.as_deref() == Some(a.as_str()), TrackAct::Author(Some(a.clone())))));
        let (period_now, billing_now, author_now) = (period(s.period), s.billing.map_or(t.track_filter_all, |b| billing_name(t, b)), s.author.clone().unwrap_or_else(|| t.track_everyone.to_owned()));
        out = out.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(super::dbpage::field_box(g, search).w(px(200.)))
                .child(combo(g, "time-period", period_now).on_mouse_down(MouseButton::Left, self.menu_on(period_menu, cx)))
                .child(combo(g, "time-billing", billing_now).on_mouse_down(MouseButton::Left, self.menu_on(billing_menu, cx)))
                .when(authors.len() > 1, |d| d.child(combo(g, "time-author", &author_now).on_mouse_down(MouseButton::Left, self.menu_on(author_menu, cx)))),
        );
        let shown = self.track_filtered(p, cx);
        let sum: i64 = shown.iter().map(|x| x.minutes as i64).sum();
        out = out.child(
            div()
                .mt(px(6.))
                .flex()
                .items_center()
                .child(text(12.5, g.muted, t.track_filter_total.replace("{n}", &shown.len().to_string()).replace("{h}", &hm(sum))))
                .child(div().flex_1().min_w_0())
                .when(!shown.is_empty(), |d| d.child(quiet(g, "time-csv", &format!("⤓  {}", t.track_copy_csv)).tooltip(super::tree::tooltip(t.track_copy_csv_hint)).on_click(self.act_on(TrackAct::ExportCsv, cx)))),
        );
        if shown.is_empty() {
            return out.child(card(g).mt(px(10.)).child(text(12.5, g.muted, t.track_no_tasks))).into_any_element();
        }
        // One table, by day (newest first): each day a band with its total, its entries under it.
        // Durée, Imputé à, Description, Demandé par, the actions.
        let w = widths(width, vec![84.0, 190.0, 0.0, 170.0, 84.0], 2, 240.0);
        let table_w: f32 = w.iter().sum();
        let mut tb = table(g, table_w).mt(px(10.));
        let heads = [t.track_duration, t.track_charge, t.track_description, t.track_requester, ""];
        let right = [true, false, false, false, true];
        tb = tb.child(head_row(g).children(heads.iter().enumerate().map(|(k, h)| cell(w[k], right[k]).min_h(px(HEAD_H)).child(text(13., g.muted, *h).font_weight(FontWeight::BOLD)))));
        let confirm = self.track_ui.as_ref().and_then(|u| u.confirm.clone());
        let open_entries = self.track_ui.as_ref().map(|u| u.open_entries.clone()).unwrap_or_default();
        let mut k = 0;
        let shown: Vec<Task> = shown.into_iter().cloned().collect();
        while k < shown.len() {
            let d = shown[k].day.clone();
            let of_day: Vec<&Task> = shown[k..].iter().take_while(|x| x.day == d).collect();
            k += of_day.len();
            let total: i64 = of_day.iter().map(|x| x.minutes as i64).sum();
            tb = tb.child(band(g, SharedString::from(format!("day-{d}")), g.muted).child(cell(w[0], true).child(text(12.5, g.text, hm(total)).font_weight(FontWeight::BOLD))).child(cell(table_w - w[0], false).child(text(13., g.text, long_day(&d, t)).font_weight(FontWeight::BOLD))));
            for task in of_day {
                let can = p.role.manages() || (p.role.writes() && task.mine);
                // What was done: its task first if any, the text (long ones folded), the files. One plain
                // line, like every cell; several (or formatted), the text from the top.
                let files = files_of(p, &format!("task:{}", task.id));
                let simple = !task.label.contains('\n') && !task.label.contains(['*', '`', '#', '[', '!', '|']) && task.item.is_none() && files.is_empty();
                let desc = if simple {
                    cell(w[2], false).child(line(12.5, g.text, task.label.clone()).flex_1().min_w_0())
                } else {
                    let long = task.label.lines().count() > 6 || task.label.len() > 600;
                    let open = open_entries.contains(&task.id);
                    let shown_text = if long && !open { task.label.lines().take(5).collect::<Vec<_>>().join("\n") } else { task.label.clone() };
                    let view = self.md_view(format!("entry:{}", task.id), &shown_text, can && (!long || open), window, cx);
                    let mut col = div().flex().flex_col().w_full().py(px(4.)).child(view);
                    if let Some(item) = &task.item {
                        col = col.child(line(11.5, g.muted, format!("☑  {}", p.item_path(item))));
                    }
                    col = col.children(self.track_files_row(g, &files, false, None, cx));
                    if long {
                        col = col.child(link(SharedString::from(format!("more-{}", task.id)), if open { t.track_show_less } else { t.track_show_more }, g.accent).mt(px(4.)).on_click(self.act_on(TrackAct::Fold(format!("entry:{}", task.id)), cx)));
                    }
                    cell(w[2], false).items_start().child(col)
                };
                let confirming = confirm.as_deref() == Some(task.id.as_str());
                let actions = cell(w[4], true).gap(px(2.)).when(can, |c| {
                    c.child(icon_button(g, SharedString::from(format!("edit-{}", task.id)), "pencil", g.muted, false).tooltip(super::tree::tooltip(t.track_edit)).on_click(self.act_on(TrackAct::EditEntry(task.id.clone()), cx)))
                        .child(icon_button(g, SharedString::from(format!("del-{}", task.id)), "trash", if confirming { hsla(RED) } else { g.muted }, confirming).tooltip(super::tree::tooltip(if confirming { t.track_delete_again } else { t.track_delete })).on_click(self.act_on(TrackAct::DeleteEntry(task.id.clone()), cx)))
                });
                let cells = vec![
                    cell(w[0], true).child(text(12.5, g.text, hm(task.minutes as i64)).font_weight(FontWeight::BOLD)),
                    cell(w[1], false).child(chip(&self.track_charged(p, task), billing_color(cx, task.billing))),
                    desc,
                    match &task.requester {
                        Some(who) => cell(w[3], false).child(initial(who, cx)).child(line(12.5, g.text, who.clone()).min_w_0()),
                        None => cell(w[3], false).child(line(12.5, g.muted, "—".to_owned())),
                    },
                    actions,
                ];
                tb = tb.child(body_row(g, SharedString::from(format!("entry-{}", task.id)), cells));
            }
        }
        out.child(if table_w <= width + 0.5 { tb.into_any_element() } else { div().id("entries-table").overflow_x_scroll().pb(px(14.)).child(tb).into_any_element() }).into_any_element()
    }

    fn track_tab_quotes(&mut self, g: &Glass, p: &Project, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let blue = hsla(cx.global::<crate::ui::Look>().theme.ansi[4]);
        let mut out = div().flex().flex_col().gap(px(10.));
        out = out.child(div().flex().items_center().mb(px(2.)).child(text(12.5, g.muted, t.track_quotes_intro).flex_1().min_w_0()).when(p.role.manages(), |d| d.child(primary(g, "quote-new", &format!("+  {}", t.track_new_quote)).on_click(self.act_on(TrackAct::NewQuote, cx)))));
        let mut quotes: Vec<&Quote> = p.quotes.iter().collect();
        // The open ones first, the newest first.
        quotes.sort_by_key(|q| (q.closed.is_some(), std::cmp::Reverse(q.day.clone())));
        if quotes.is_empty() {
            out = out.child(card(g).child(text(12.5, g.muted, t.track_no_quotes)));
        }
        let unfolded = self.track_ui.as_ref().map(|u| u.open_quotes.clone()).unwrap_or_default();
        for q in quotes {
            let r = p.quote_rollup(q);
            // Open quotes unfolded, closed ones folded, but for those clicked.
            let open = q.closed.is_none() != unfolded.contains(&q.id);
            let menu = vec![act_entry(t.track_edit, TrackAct::EditQuote(q.id.clone())), act_entry(if q.closed.is_some() { t.track_reopen } else { t.track_close }, TrackAct::CloseQuote(q.id.clone(), q.closed.is_none())), MenuEntry::Separator, act_entry(t.track_delete, TrackAct::DeleteQuote(q.id.clone()))];
            let head = div()
                .id(SharedString::from(format!("quote-head-{}", q.id)))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .on_click(self.act_on(TrackAct::Fold(q.id.clone()), cx))
                .child(text(14., g.muted, if open { "▾" } else { "▸" }))
                .when_some(q.number.clone(), |d, n| d.child(chip(&n, blue)))
                .child(text(15., if q.closed.is_some() { g.muted } else { g.text }, q.label.clone()).font_weight(FontWeight::BOLD))
                .child(chip(if q.closed.is_some() { t.track_closed } else { t.track_open }, if q.closed.is_some() { g.muted } else { hsla(GREEN) }))
                .child(div().flex_1().min_w_0())
                .child(text(11.5, g.muted, show_day(&q.day)))
                .when(p.role.manages(), |d| d.child(link(SharedString::from(format!("quote-menu-{}", q.id)), "⋯", g.text).text_size(px(16.)).on_mouse_down(MouseButton::Left, self.menu_on(menu, cx))));
            let f = if r.estimate > 0 { r.spent as f32 / r.estimate as f32 } else { 0.0 };
            let planned = if r.estimate > 0 { hm(r.estimate as i64) } else { t.track_not_estimated.to_owned() };
            let mut c = card(g)
                .child(head)
                .child(div().mt(px(8.)).child(gauge(g, f, if f > 1.0 { hsla(RED) } else { blue })))
                .child(div().mt(px(4.)).flex().gap(px(6.)).child(text(12., if f > 1.0 { hsla(RED) } else { g.muted }, t.track_quote_line.replace("{used}", &hm(r.spent as i64)).replace("{of}", &planned))).when(r.count > 0, |d| d.child(text(12., g.muted, format!("·  {}", t.track_done_of.replace("{k}", &r.done.to_string()).replace("{n}", &r.count.to_string()))))));
            if open {
                if let Some(note) = q.note.as_deref().filter(|n| !n.trim().is_empty()) {
                    let view = self.md_view(format!("quote:{}", q.id), note, p.role.manages(), window, cx);
                    c = c.child(div().mt(px(10.)).child(view));
                }
                let files = files_of(p, &format!("quote:{}", q.id));
                c = c.children(self.track_files_row(g, &files, p.role.manages(), p.role.manages().then(|| format!("quote:{}", q.id)), cx));
                c = c.child(div().mt(px(6.)).child(self.track_items_tree(g, p, Some(&q.id), width - 34.0, window, cx)));
            }
            out = out.child(c);
        }
        // The project's own planned tasks (in no quote).
        if !p.children(None, None).is_empty() || p.role.manages() {
            out = out.child(card(g).mt(px(8.)).child(heading(g, t.track_own_items)).child(text(11.5, g.muted, t.track_own_items_hint)).child(div().mt(px(8.)).child(self.track_items_tree(g, p, None, width - 34.0, window, cx))));
        }
        out.into_any_element()
    }

    /// The planned tasks of a quote (or the project's own), as a table (sub-tasks under theirs); a task
    /// added at the end.
    fn track_items_tree(&mut self, g: &Glass, p: &Project, quote: Option<&str>, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let rows = walk_items(p, quote);
        let mut out = div().flex().flex_col();
        if rows.is_empty() {
            out = out.child(text(12., g.muted, t.track_no_items));
        } else {
            let today = track::today();
            let muted = |s: &str| text(12.5, g.muted, s.to_owned());
            let plain = |s: String| line(12.5, g.text, s);
            // Tâche, État, Demandeur, Fin prévue, Env., Passé, Estimé, %, the actions.
            let w = widths(width, vec![0.0, 112.0, 104.0, 88.0, 74.0, 76.0, 76.0, 58.0, 64.0], 0, 220.0);
            let table_w: f32 = w.iter().sum();
            const RIGHT: [bool; 9] = [false, false, false, false, false, true, true, true, true];
            let heads = [t.track_task_col, t.track_status, t.track_requester, t.track_due, t.track_env_short, t.track_spent_short, t.track_estimate_short, "%", ""];
            let mut tb = table(g, table_w).child(head_row(g).children(heads.iter().enumerate().map(|(k, h)| cell(w[k], RIGHT[k]).min_h(px(HEAD_H)).child(text(13., g.muted, *h).font_weight(FontWeight::BOLD)))));
            let open_items = self.track_ui.as_ref().map(|u| u.open_items.clone()).unwrap_or_default();
            for (item, depth) in &rows {
                let r = p.rollup(item);
                let open = open_items.contains(&item.id);
                let siblings = p.children(quote, item.parent.as_deref());
                let at = siblings.iter().position(|s| s.id == item.id).unwrap_or(0);
                let has_body = item.body.as_deref().is_some_and(|b| !b.trim().is_empty());
                // Its description unfolded under it with a click (its title, or the arrow).
                let title = div()
                    .id(SharedString::from(format!("item-title-{}", item.id)))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .min_w_0()
                    .flex_1()
                    .when(has_body, |d| d.cursor_pointer().on_click(self.act_on(TrackAct::Fold(format!("item:{}", item.id)), cx)).child(text(12., g.muted, if open { "▾" } else { "▸" })))
                    .child(div().w(px(*depth as f32 * 18.)).flex_none())
                    .child(line(13., if item.status.closed() { g.muted } else { g.text }, if *depth > 0 { format!("↳ {}", item.title) } else { item.title.clone() }).when_some(item.comment.clone(), |d, c| d.child(div().text_size(px(12.)).italic().text_color(g.muted).child(format!("  ·  {c}")))))
                    .tooltip(super::tree::tooltip(format!("{}{}", item.title, item.comment.as_ref().map(|c| format!("\n{c}")).unwrap_or_default())));
                let status = if p.role.writes() {
                    div().id(SharedString::from(format!("item-st-{}", item.id))).child(pill(item.status, t, g)).on_mouse_down(MouseButton::Left, self.menu_on(status_menu(&p.id, item, t), cx)).into_any_element()
                } else {
                    pill(item.status, t, g).cursor_default().into_any_element()
                };
                let over = r.estimate > 0 && r.spent > r.estimate;
                let mut menu = vec![act_entry(t.track_edit, TrackAct::EditItem(item.id.clone()))];
                if *depth < 2 {
                    menu.push(act_entry(&format!("+  {}", t.track_new_subtask), TrackAct::NewItem { quote: quote.map(str::to_owned), parent: Some(item.id.clone()) }));
                }
                if at > 0 {
                    menu.push(act_entry(&format!("↑  {}", t.track_move_up), TrackAct::Move(item.id.clone(), -1)));
                }
                if at + 1 < siblings.len() {
                    menu.push(act_entry(&format!("↓  {}", t.track_move_down), TrackAct::Move(item.id.clone(), 1)));
                }
                menu.push(MenuEntry::Separator);
                menu.push(act_entry(t.track_delete, TrackAct::DeleteItem(item.id.clone())));
                let actions = cell(w[8], true)
                    .when(p.role.writes(), |c| c.child(link(SharedString::from(format!("item-log-{}", item.id)), "⏱", g.muted).tooltip(super::tree::tooltip(t.track_log_on_item)).on_click(self.act_on(TrackAct::NewEntry { quote: quote.map(str::to_owned), item: Some(item.id.clone()) }, cx))))
                    .when(p.role.manages(), |c| c.child(link(SharedString::from(format!("item-menu-{}", item.id)), "⋯", g.text).text_size(px(15.)).on_mouse_down(MouseButton::Left, self.menu_on(menu, cx))));
                let late = item.late(&today);
                let cells = vec![
                    cell(w[0], false).child(title),
                    cell(w[1], false).child(status),
                    cell(w[2], false).child(item.requester.clone().map_or_else(|| muted("—"), plain)),
                    cell(w[3], false).child(item.due.as_deref().map_or_else(|| muted("—"), |d| plain(short_day(d)).text_color(if late { hsla(RED) } else { g.text }))),
                    cell(w[4], false).child(item.env.as_deref().map_or_else(|| muted("—"), |e| chip(env_name(e), env_color(e, g)))),
                    cell(w[5], true).child(if r.spent > 0 { plain(hm(r.spent as i64)).text_color(if over { hsla(RED) } else { g.text }) } else { muted("—") }),
                    cell(w[6], true).child(if r.estimate > 0 { plain(hm(r.estimate as i64)) } else { muted("—") }),
                    cell(w[7], true).child(item.progress().map_or_else(|| muted("—"), |v| plain(format!("{v} %")))),
                    actions,
                ];
                tb = tb.child(body_row(g, SharedString::from(format!("item-row-{}", item.id)), cells));
                // Its description, unfolded: across the table, under it.
                if open && let Some(body) = item.body.as_deref() {
                    let indent = 34.0 + *depth as f32 * 20.0;
                    let view = self.md_view(format!("item:{}", item.id), body, p.role.manages(), window, cx);
                    let files = files_of(p, &format!("item:{}", item.id));
                    let files = self.track_files_row(g, &files, p.role.manages(), p.role.writes().then(|| format!("item:{}", item.id)), cx);
                    tb = tb.child(div().flex().bg(with_alpha_hsla(g.hover, g.hover.a * 0.5)).border_b_1().border_color(g.edge).pl(px(indent)).pr(px(CELL_PAD)).py(px(8.)).child(div().flex().flex_col().flex_1().min_w_0().child(view).children(files)));
                }
            }
            out = out.child(if table_w <= width + 0.5 { tb.into_any_element() } else { div().id(SharedString::from(format!("items-table-{quote:?}"))).overflow_x_scroll().pb(px(14.)).child(tb).into_any_element() });
        }
        if p.role.manages() {
            out = out.child(link(SharedString::from(format!("item-new-{quote:?}")), &format!("+  {}", t.track_new_item), g.accent).mt(px(8.)).on_click(self.act_on(TrackAct::NewItem { quote: quote.map(str::to_owned), parent: None }, cx)));
        }
        out.into_any_element()
    }

    fn track_tab_counters(&mut self, g: &Glass, p: &Project, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let mut out = div().flex().flex_col().gap(px(10.));
        if let Some(b) = self.track_spent_banner(g, p, cx) {
            out = out.child(b);
        }
        out = out.child(div().flex().items_center().mb(px(2.)).child(text(12.5, g.muted, t.track_counters_intro).flex_1().min_w_0()).when(p.role.manages(), |d| d.child(primary(g, "counter-new", &format!("+  {}", t.track_new_counter)).on_click(self.act_on(TrackAct::NewCounter(None), cx)))));
        if p.counters.is_empty() {
            out = out.child(card(g).child(text(12.5, g.muted, t.track_no_counter)));
        }
        let unfolded = self.track_ui.as_ref().map(|u| u.open_quotes.clone()).unwrap_or_default();
        for c in p.counters.iter().rev() {
            let open = unfolded.contains(&c.id);
            let (state, color) = if c.closed.is_some() {
                (t.track_closed, g.muted)
            } else if c.left() <= 0 {
                (t.track_used_up, hsla(RED))
            } else {
                (t.track_open, hsla(GREEN))
            };
            let menu = vec![act_entry(t.track_edit, TrackAct::EditCounter(c.id.clone())), act_entry(if c.closed.is_some() { t.track_reopen } else { t.track_close }, TrackAct::CloseCounter(c.id.clone(), c.closed.is_none())), MenuEntry::Separator, act_entry(t.track_delete, TrackAct::DeleteCounter(c.id.clone()))];
            let head = div()
                .id(SharedString::from(format!("counter-head-{}", c.id)))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .on_click(self.act_on(TrackAct::Fold(c.id.clone()), cx))
                .child(text(14., g.muted, if open { "▾" } else { "▸" }))
                .child(text(15., if c.closed.is_some() { g.muted } else { g.text }, c.label.clone()).font_weight(FontWeight::BOLD))
                .child(chip(state, color))
                .child(div().flex_1().min_w_0())
                .child(text(11.5, g.muted, t.track_since_day.replace("{d}", &show_day(&c.day))))
                .when(p.role.manages(), |d| d.child(link(SharedString::from(format!("counter-menu-{}", c.id)), "⋯", g.text).text_size(px(16.)).on_mouse_down(MouseButton::Left, self.menu_on(menu, cx))));
            let left_c = left_color(g, c.left(), c.minutes);
            let stats = div().mt(px(10.)).flex().gap(px(26.)).children([(t.track_bought, hm(c.minutes as i64), g.text), (t.track_used, hm(c.used as i64), g.text), (t.track_remaining, hm(c.left()), if left_c == g.muted { g.text } else { left_c })].into_iter().map(|(label, value, color)| div().flex().flex_col().child(text(11., g.muted, label)).child(text(18., color, value))));
            let files = files_of(p, &format!("counter:{}", c.id));
            let fraction = if c.minutes > 0 { c.used as f32 / c.minutes as f32 } else { 1.0 };
            let mut k = card(g).child(head).child(stats).children(self.track_files_row(g, &files, p.role.manages(), (open && p.role.manages()).then(|| format!("counter:{}", c.id)), cx)).child(div().mt(px(6.)).child(gauge(g, fraction, left_color_bar(g, c.left(), c.minutes))));
            if open {
                let entries: Vec<&Task> = p.tasks.iter().filter(|x| x.counter.as_deref() == Some(c.id.as_str())).collect();
                if entries.is_empty() {
                    k = k.child(text(12., g.muted, t.track_no_tasks).mt(px(10.)));
                } else {
                    // Its entries: a table, Date, Durée, Description, Demandé par.
                    let w = widths(width - 34.0, vec![110.0, 84.0, 0.0, 150.0], 2, 160.0);
                    let right = [false, true, false, false];
                    let mut tb = table(g, w.iter().sum()).mt(px(10.)).child(head_row(g).children([t.track_day, t.track_duration, t.track_description, t.track_requester].iter().enumerate().map(|(n, h)| cell(w[n], right[n]).min_h(px(HEAD_H)).child(text(13., g.muted, *h).font_weight(FontWeight::BOLD)))));
                    for task in entries {
                        tb = tb.child(body_row(
                            g,
                            SharedString::from(format!("ce-{}", task.id)),
                            vec![
                                cell(w[0], false).child(text(12.5, g.text, short_day(&task.day))),
                                cell(w[1], true).child(text(12.5, g.text, hm(task.minutes as i64)).font_weight(FontWeight::BOLD)),
                                cell(w[2], false).child(line(12.5, g.text, first_line(&task.label)).flex_1().min_w_0()),
                                cell(w[3], false).child(line(12.5, g.muted, task.requester.clone().unwrap_or_else(|| "—".into()))),
                            ],
                        ));
                    }
                    k = k.child(tb);
                }
            }
            out = out.child(k);
        }
        out.into_any_element()
    }

    /// The entries shown, as CSV for a spreadsheet (semicolons, hours with a comma).
    fn track_csv(&self, p: &Project, cx: &gpui::App) -> String {
        let t = self.config.settings.language.strings();
        let cell = |s: &str| format!("\"{}\"", s.replace('"', "\"\"").replace('\n', " "));
        let mut out = vec![t.track_csv_head.to_owned()];
        for x in self.track_filtered(p, cx) {
            let hours = format!("{:.2}", x.minutes as f64 / 60.0).replace('.', ",");
            let item = x.item.as_ref().map(|i| p.item_path(i)).unwrap_or_default();
            out.push([show_day(&x.day), hours, cell(&self.track_charged(p, x)), cell(&item), cell(&x.label), cell(x.requester.as_deref().unwrap_or(""))].join(";"));
        }
        out.join("\n")
    }

    /// Does what was clicked.
    pub(super) fn track_act(&mut self, act: TrackAct, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_track_ui(cx);
        let id = self.config.settings.track_selected.clone().unwrap_or_default();
        let p = track(cx).projects.get(&id).cloned();
        let t = self.config.settings.language.strings();
        let Some(ui) = self.track_ui.as_mut() else { return };
        let toggle = |set: &mut HashSet<String>, k: String| {
            if !set.remove(&k) {
                set.insert(k);
            }
        };
        match act {
            TrackAct::Select(sel) => self.track_select(sel, window, cx),
            TrackAct::NewProject => self.track_form_open(Form::new_project(), window, cx),
            TrackAct::Import => self.track_import_open(cx),
            TrackAct::Edit => self.track_edit_open(window, cx),
            TrackAct::OpenProfile(profile) => {
                self.close_page(window, cx);
                self.open_item(profile, window, cx);
            }
            TrackAct::Refresh => {
                self.track_refresh(cx);
                if !id.is_empty() {
                    self.track_fetch(&id, false, cx);
                }
            }
            TrackAct::Tab(tab) => {
                ui.tab = tab;
                ui.confirm = None;
                ui.scroll.set_offset(gpui::point(px(0.), px(0.)));
            }
            TrackAct::ShowTasks(on) => ui.tasks.shown = on,
            TrackAct::ShowArchived(on) => cx.global_mut::<Shared>().track.show_archived = on,
            TrackAct::Fold(k) => {
                if let Some(e) = k.strip_prefix("entry:") {
                    toggle(&mut ui.open_entries, e.to_owned());
                } else if let Some(i) = k.strip_prefix("item:") {
                    toggle(&mut ui.open_items, i.to_owned());
                } else {
                    toggle(&mut ui.open_quotes, k);
                }
            }
            TrackAct::Period(v) => ui.period = v,
            TrackAct::Billing(b) => ui.billing = b,
            TrackAct::Author(a) => ui.author = a,
            TrackAct::TasksClient(c) => (ui.tasks.client, ui.tasks.project) = (c, None),
            TrackAct::TasksProject(p) => ui.tasks.project = p,
            TrackAct::TasksArchives(on) => (ui.tasks.archives, ui.tasks.status) = (on, None),
            TrackAct::TasksStatus(s) => ui.tasks.status = s,
            TrackAct::TasksFold(pid) => toggle(&mut ui.tasks.folded, pid),
            TrackAct::TasksFilter(c, v) => match v {
                None => ui.tasks.cols[c].clear(),
                Some(v) => {
                    if !ui.tasks.cols[c].remove(&v) {
                        ui.tasks.cols[c].insert(v);
                    }
                }
            },
            // Its project opened, its window on it.
            TrackAct::OpenTask(pid, item) => {
                let form = track(cx).projects.get(&pid).and_then(|p| p.items.iter().find(|i| i.id == item)).map(Form::item_of);
                self.track_select(Some(pid), window, cx);
                if let Some(ui) = self.track_ui.as_mut() {
                    ui.tab = Tab::Quotes;
                }
                if let Some(f) = form {
                    self.track_form_open(f, window, cx);
                }
            }
            TrackAct::NewTaskIn(pid) => {
                self.track_select(Some(pid), window, cx);
                if let Some(ui) = self.track_ui.as_mut() {
                    ui.tab = Tab::Quotes;
                }
                self.track_form_open(Form::new_item(None, None), window, cx);
            }
            TrackAct::NewEntry { quote, item } => {
                if let Some(p) = &p {
                    self.track_form_open(Form::new_entry(p, quote, item), window, cx);
                }
            }
            TrackAct::EditEntry(task) => {
                if let Some(x) = p.as_ref().and_then(|p| p.tasks.iter().find(|x| x.id == task)) {
                    self.track_form_open(Form::entry_of(x), window, cx);
                }
            }
            TrackAct::DeleteEntry(task) => {
                if ui.confirm.as_deref() == Some(task.as_str()) {
                    ui.confirm = None;
                    self.track_write(cx, move |c| c.delete_task(&id, &task));
                } else {
                    ui.confirm = Some(task);
                }
            }
            TrackAct::NewQuote => self.track_form_open(Form::new_quote(), window, cx),
            TrackAct::EditQuote(quote) => {
                if let Some(q) = p.as_ref().and_then(|p| p.quotes.iter().find(|q| q.id == quote)) {
                    self.track_form_open(Form::quote_of(q), window, cx);
                }
            }
            TrackAct::CloseQuote(quote, closed) => self.track_write(cx, move |c| c.update_quote(&id, &quote, serde_json::json!({ "closed": closed }))),
            TrackAct::DeleteQuote(quote) => self.track_write(cx, move |c| c.delete_quote(&id, &quote)),
            TrackAct::NewCounter(minutes) => self.track_form_open(Form::new_counter(minutes), window, cx),
            TrackAct::EditCounter(counter) => {
                if let Some(c) = p.as_ref().and_then(|p| p.counters.iter().find(|c| c.id == counter)) {
                    self.track_form_open(Form::counter_of(c), window, cx);
                }
            }
            TrackAct::CloseCounter(counter, closed) => self.track_write(cx, move |c| c.update_counter(&id, &counter, serde_json::json!({ "closed": closed }))),
            TrackAct::DeleteCounter(counter) => self.track_write(cx, move |c| c.delete_counter(&id, &counter)),
            TrackAct::NewItem { quote, parent } => self.track_form_open(Form::new_item(quote, parent), window, cx),
            TrackAct::EditItem(item) => {
                if let Some(i) = p.as_ref().and_then(|p| p.items.iter().find(|i| i.id == item)) {
                    self.track_form_open(Form::item_of(i), window, cx);
                }
            }
            TrackAct::SetStatus(pid, item, status) => self.track_write(cx, move |c| c.update_item(&pid, &item, serde_json::json!({ "status": status.word() }))),
            TrackAct::DeleteItem(item) => self.track_write(cx, move |c| c.delete_item(&id, &item)),
            TrackAct::Move(item, by) => {
                // Swapped with its neighbour: both get their place.
                let Some(p) = &p else { return };
                let Some(i) = p.items.iter().find(|x| x.id == item) else { return };
                let siblings = p.children(i.quote.as_deref(), i.parent.as_deref());
                let Some(at) = siblings.iter().position(|s| s.id == item) else { return };
                let to = at as i64 + by;
                if to < 0 || to as usize >= siblings.len() {
                    return;
                }
                let mut order: Vec<String> = siblings.iter().map(|s| s.id.clone()).collect();
                order.swap(at, to as usize);
                self.track_write(cx, move |c| {
                    let mut last = Err("nothing moved".to_owned());
                    for (k, id_k) in order.iter().enumerate() {
                        last = c.update_item(&id, id_k, serde_json::json!({ "position": k }));
                        last.as_ref().map_err(String::clone)?;
                    }
                    last
                });
            }
            TrackAct::ExportCsv => {
                let Some(p) = p else { return };
                // A BOM, so that Excel reads the accents right.
                let csv = format!("\u{feff}{}\r\n", self.track_csv(&p, cx).replace('\n', "\r\n"));
                let name = format!("{} - {} {}.csv", p.name, t.track_csv_file, track::today()).replace(['/', '\\', ':'], "-");
                let dir = directories::UserDirs::new().and_then(|d| d.download_dir().map(|p| p.to_path_buf())).or_else(|| directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf())).unwrap_or_default();
                let answer = cx.prompt_for_new_path(&dir, Some(&name));
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(path))) = answer.await else { return };
                    let _ = this.update(cx, |this, cx| {
                        match std::fs::write(&path, csv) {
                            Ok(()) => this.notice(true, t.track_csv_copied.replace("{file}", &path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()), String::new(), None, true),
                            Err(e) => this.errors.push(format!("{} : {e}", path.display())),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            TrackAct::FilePick(on) => {
                let answer = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(paths))) = answer.await else { return };
                    let _ = this.update(cx, |this, cx| {
                        let id = this.config.settings.track_selected.clone().unwrap_or_default();
                        let sent = this.track_attach(&id, &on, paths, cx);
                        this.track_form_sent(sent);
                        cx.notify();
                    });
                })
                .detach();
            }
            TrackAct::FileOpen(f) => self.track_open_file(&id, &f, cx),
            TrackAct::FileDelete(f) => self.track_delete_file(&id, &f, cx),
            TrackAct::Form(a) => self.track_form_act(a, p.as_ref(), window, cx),
        }
        cx.notify();
    }

    /// The "Suivi" island: the projects by client, a click shows one.
    pub(super) fn track_island(&self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let selected = self.config.settings.track_selected.clone();
        let d = track(cx);
        let shown = d.shown();
        let notes: HashMap<String, (String, Hsla)> = shown.iter().filter_map(|s| d.projects.get(&s.id).and_then(|p| p.current_counter().map(|c| (s.id.clone(), (hm(c.left()), left_color(g, c.left(), c.minutes)))))).collect();
        let empty = matches!(d.list, Some(Ok(ref l)) if l.is_empty());
        let row = |id: SharedString, active: bool| {
            div().id(id).h(px(30.)).flex_none().flex().items_center().gap(px(8.)).px(px(10.)).rounded(px(8.)).cursor_pointer().when(active, |d| d.bg(g.picked)).when(!active, |d| d.hover(|s| s.bg(g.hover)))
        };
        let mut list = div().id("track-island").flex().flex_col().gap(px(2.)).flex_1().min_h_0().overflow_y_scroll();
        list = list.child(row("track-all".into(), selected.is_none()).child(icon("clock", 14., g.muted)).child(text(13., if selected.is_none() { g.text } else { g.muted }, t.track_all)).on_click(self.act_on(TrackAct::Select(None), cx)));
        let mut client: Option<Option<String>> = None;
        for s in shown {
            if client.as_ref() != Some(&s.client) {
                client = Some(s.client.clone());
                list = list.child(div().mt(px(8.)).px(px(10.)).pb(px(2.)).text_size(px(10.5)).text_color(with_alpha_hsla(g.muted, 0.75)).child(s.client.as_deref().unwrap_or(t.track_no_client).to_uppercase()));
            }
            let active = selected.as_deref() == Some(s.id.as_str());
            let dot = color_of(s.color.as_deref()).map(hsla).unwrap_or(with_alpha_hsla(g.muted, 0.6));
            // The hours left on its current counter, on the right.
            let note = notes.get(&s.id).cloned();
            list = list.child(
                row(SharedString::from(format!("track-row-{}", s.id)), active)
                    .child(div().size(px(9.)).flex_none().rounded_full().bg(dot))
                    .child(line(13., if active { g.text } else { g.muted }, s.name.clone()).flex_1().min_w_0())
                    .when_some(note, |d, (text_, color)| d.child(text(11., color, text_)))
                    .on_click(self.act_on(TrackAct::Select(Some(s.id.clone())), cx)),
            );
        }
        if empty || self.config.profiles.iter().any(|p| !self.config.settings.track_profiles.values().any(|v| *v == p.id)) {
            list = list.child(div().h(px(6.))).child(row("track-import-row".into(), false).child(text(12., with_alpha_hsla(g.muted, 0.85), t.track_import_row)).on_click(self.act_on(TrackAct::Import, cx)));
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(4.))
            .child(div().flex().items_center().h(px(28.)).px(px(4.)).child(text(12., g.muted, t.cat_track.to_uppercase()).font_weight(FontWeight::BOLD).flex_1().min_w_0()).child(super::island::small_button(g, "track-plus", "plus").tooltip(super::tree::tooltip(t.track_new)).on_click(self.act_on(TrackAct::NewProject, cx))))
            .child(list)
            .into_any_element()
    }
}
