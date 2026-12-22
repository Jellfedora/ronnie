//! The process page, opened from the header's CPU / RAM: every process of the machine, what it uses, the
//! ports it listens on and the Ronnie tab it was started in; filtered, sorted, grouped by name, and
//! stopped (asked first, killed if it won't). As egui's (app/procs.rs); the reading is `crate::procs`.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AnyElement, ClickEvent, Context, Entity, Hsla, SharedString, Subscription, Window, div, prelude::*, px, rgb, uniform_list};

use super::trackpage::{line, text};
use super::{Page, Shell, with_alpha_hsla};
use crate::i18n::Strings;
use crate::procs::{Monitor, Port, Proc, Snapshot};
use crate::ui::colors::Glass;
use crate::ui::field::{Field, FieldEvent};
use crate::ui::icons::icon;

const ROW: f32 = 28.0;
/// A stop asked: after this long, the process still there can be killed.
const FORCE_AFTER: Duration = Duration::from_secs(3);
/// A first click on "Stop" waits this long for the second.
const CONFIRM_FOR: Duration = Duration::from_secs(4);
const ACTION_W: f32 = 100.0;

pub(super) fn procs_orange() -> Hsla {
    rgb(0xe08a3c).into()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Column {
    Name,
    Pid,
    Ports,
    Cpu,
    Memory,
    Disk,
    Time,
}

/// A line of the list: a process, or those of one name when grouped.
#[derive(Clone)]
struct Row {
    pids: Vec<u32>,
    name: String,
    command: String,
    exe: Option<String>,
    cpu: f32,
    memory: u64,
    read: u64,
    written: u64,
    run_time: u64,
    mine: bool,
    ports: Vec<Port>,
    /// The tab whose pane runs it.
    tab: Option<usize>,
}

/// What the list is worked out from: the same, the same rows.
#[derive(Clone, PartialEq)]
struct Key {
    generation: u64,
    filter: String,
    mine: bool,
    ports_only: bool,
    ronnie_only: bool,
    grouped: bool,
    sort: Column,
    desc: bool,
}

#[derive(Clone)]
pub(super) enum ProcsAct {
    Toggle(u8),
    ClearFilter,
    Sort(Column),
    Select((String, u32)),
    Stop(usize, bool),
    Confirm(u32),
    Group(String),
    Tab(usize),
    Port(u16),
    Close,
}

pub(super) struct ProcsUi {
    monitor: Option<Monitor>,
    filter: Entity<Field>,
    _filter_sub: Subscription,
    mine: bool,
    ports_only: bool,
    ronnie_only: bool,
    grouped: bool,
    sort: Column,
    desc: bool,
    confirm: Option<(u32, Instant)>,
    stopping: HashMap<u32, Instant>,
    rows: Rc<Vec<Row>>,
    key: Option<Key>,
    /// The pointer is on the list (or a stop is being confirmed): the rows keep their places.
    hold: bool,
    selected: Option<(String, u32)>,
}

/// What a row stays the same row by: its process, or its name when grouped.
fn row_id(row: &Row, grouped: bool) -> (String, u32) {
    if grouped { (row.name.clone(), 0) } else { (String::new(), row.pids[0]) }
}

fn numeric(column: Column) -> bool {
    !matches!(column, Column::Name | Column::Ports)
}

/// "3 j", "5 h 12", "12 min", "40 s".
fn duration(seconds: u64, t: &Strings) -> String {
    match seconds {
        s if s >= 86_400 => t.procs_days.replace("{n}", &(s / 86_400).to_string()),
        s if s >= 3_600 => format!("{} h {:02}", s / 3_600, s % 3_600 / 60),
        s if s >= 60 => format!("{} min", s / 60),
        s => format!("{s} s"),
    }
}

fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// A gauge in the header: its value, a bar, its name.
fn meter(g: &Glass, name: &'static str, value: String, fraction: f32, color: Hsla) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(text(12., g.text, value).font_family(crate::ui::pane::mono_font()))
        .child(div().w(px(70.)).h(px(6.)).rounded(px(3.)).bg(g.hover).child(div().h_full().rounded(px(3.)).bg(color).w(gpui::relative(fraction.clamp(0.0, 1.0)))))
        .child(text(11., g.muted, name))
}

impl Shell {
    fn ensure_procs_ui(&mut self, cx: &mut Context<Self>) {
        if self.procs_ui.is_some() {
            return;
        }
        let t = self.config.settings.language.strings();
        let filter = cx.new(|cx| Field::new(t.procs_filter_hint, cx));
        let sub = cx.subscribe(&filter, |_: &mut Self, _, _: &FieldEvent, cx| cx.notify());
        self.procs_ui = Some(ProcsUi { monitor: None, filter, _filter_sub: sub, mine: true, ports_only: false, ronnie_only: false, grouped: false, sort: Column::Cpu, desc: true, confirm: None, stopping: HashMap::new(), rows: Rc::new(Vec::new()), key: None, hold: false, selected: None });
    }

    pub(super) fn open_procs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Some(Page::Notes) {
            cx.global_mut::<super::Shared>().notes.flush();
        }
        self.ensure_procs_ui(cx);
        self.page = Some(Page::Procs);
        window.focus(&self.focus);
        cx.notify();
    }

    /// The page left: its reading thread stops, to start again with the page.
    pub(super) fn procs_poll(&mut self) {
        if self.page != Some(Page::Procs)
            && let Some(ui) = self.procs_ui.as_mut()
            && ui.monitor.is_some()
        {
            ui.monitor = None;
            ui.key = None;
            ui.rows = Rc::new(Vec::new());
        }
    }

    /// The rows for what's asked, worked out again only when it changed.
    fn procs_rows(&mut self, snapshot: &Snapshot, cx: &gpui::App) {
        let shells: HashMap<u32, usize> = self.tabs.iter().enumerate().flat_map(|(i, tab)| tab.panes.values().filter_map(move |p| Some((p.read(cx).term.pid()?, i)))).collect();
        let Some(p) = self.procs_ui.as_mut() else { return };
        let key = Key { generation: snapshot.generation, filter: p.filter.read(cx).text().to_owned(), mine: p.mine, ports_only: p.ports_only, ronnie_only: p.ronnie_only, grouped: p.grouped, sort: p.sort, desc: p.desc };
        if p.key.as_ref() == Some(&key) {
            return;
        }
        // Each process's tab: the first shell among its ancestors.
        let parents: HashMap<u32, Option<u32>> = snapshot.procs.iter().map(|p| (p.pid, p.parent)).collect();
        let tab_of = |pid: u32| {
            let mut at = Some(pid);
            for _ in 0..64 {
                let pid = at?;
                if let Some(tab) = shells.get(&pid) {
                    return Some(*tab);
                }
                at = parents.get(&pid).copied().flatten().filter(|p| *p != pid);
            }
            None
        };
        let words: Vec<String> = key.filter.split_whitespace().map(|w| w.trim_start_matches(':').to_lowercase()).collect();
        let matches = |p: &Proc| words.iter().all(|w| p.name.to_lowercase().contains(w) || p.pid.to_string() == *w || p.ports.iter().any(|port| port.port.to_string() == *w) || p.command.to_lowercase().contains(w));
        let row = |p: &Proc| Row { pids: vec![p.pid], name: p.name.clone(), command: p.command.clone(), exe: p.exe.clone(), cpu: p.cpu, memory: p.memory, read: p.read, written: p.written, run_time: p.run_time, mine: p.mine, ports: p.ports.clone(), tab: tab_of(p.pid) };
        let kept = snapshot.procs.iter().filter(|p| (!key.mine || p.mine) && (!key.ports_only || !p.ports.is_empty()) && matches(p)).map(row).filter(|r| !key.ronnie_only || r.tab.is_some());
        let mut rows: Vec<Row> = if key.grouped {
            let mut groups: Vec<Row> = Vec::new();
            let mut at: HashMap<String, usize> = HashMap::new();
            for r in kept {
                match at.get(&r.name) {
                    Some(&i) => {
                        let g = &mut groups[i];
                        g.pids.extend(r.pids);
                        g.cpu += r.cpu;
                        g.memory += r.memory;
                        g.read += r.read;
                        g.written += r.written;
                        g.run_time = g.run_time.max(r.run_time);
                        g.mine &= r.mine;
                        g.ports.extend(r.ports);
                        g.tab = g.tab.or(r.tab);
                    }
                    None => {
                        at.insert(r.name.clone(), groups.len());
                        groups.push(r);
                    }
                }
            }
            for g in &mut groups {
                g.ports.sort();
                g.ports.dedup_by_key(|p| p.port);
            }
            groups
        } else {
            kept.collect()
        };
        // Only new figures while the list is held: the rows already there stay where they are.
        let held = p.hold && p.key.as_ref().is_some_and(|k| Key { generation: key.generation, ..k.clone() } == key);
        let place: HashMap<(String, u32), usize> = if held { p.rows.iter().enumerate().map(|(i, r)| (row_id(r, key.grouped), i)).collect() } else { HashMap::new() };
        rows.sort_by(|a, b| {
            let order = match key.sort {
                Column::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                Column::Pid => a.pids[0].cmp(&b.pids[0]),
                Column::Ports => match (a.ports.first(), b.ports.first()) {
                    (Some(x), Some(y)) => x.port.cmp(&y.port),
                    (Some(_), None) => return std::cmp::Ordering::Less,
                    (None, Some(_)) => return std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                },
                Column::Cpu => a.cpu.total_cmp(&b.cpu),
                Column::Memory => a.memory.cmp(&b.memory),
                Column::Disk => (a.read + a.written).cmp(&(b.read + b.written)),
                Column::Time => a.run_time.cmp(&b.run_time),
            };
            let order = if key.desc { order.reverse() } else { order };
            order.then_with(|| a.pids[0].cmp(&b.pids[0]))
        });
        if held {
            rows.sort_by_key(|r| place.get(&row_id(r, key.grouped)).copied().unwrap_or(usize::MAX));
        }
        p.rows = Rc::new(rows);
        p.key = Some(key);
    }

    pub(super) fn procs_act(&mut self, act: ProcsAct, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(p) = self.procs_ui.as_mut() else { return };
        match act {
            ProcsAct::Toggle(k) => match k {
                0 => p.mine = !p.mine,
                1 => p.ports_only = !p.ports_only,
                2 => p.ronnie_only = !p.ronnie_only,
                _ => p.grouped = !p.grouped,
            },
            ProcsAct::ClearFilter => p.filter.clone().update(cx, |f, cx| f.set_text("", cx)),
            ProcsAct::Sort(column) => {
                if p.sort == column {
                    p.desc = !p.desc;
                } else {
                    p.sort = column;
                    // Numbers: the biggest first; words: from A.
                    p.desc = numeric(column) && column != Column::Pid;
                }
            }
            ProcsAct::Select(id) => p.selected = if p.selected.as_ref() == Some(&id) { None } else { Some(id) },
            ProcsAct::Confirm(pid) => p.confirm = Some((pid, Instant::now())),
            ProcsAct::Stop(i, force) => {
                let Some(row) = p.rows.get(i).cloned() else { return };
                for &pid in &row.pids {
                    match crate::procs::stop(pid, force) {
                        Ok(()) => {
                            crate::log::info(&format!("Process {} ({pid}) {}", row.name, if force { "killed" } else { "asked to stop" }));
                            p.stopping.insert(pid, Instant::now());
                        }
                        Err(e) => self.errors.push(t.procs_stop_failed.replace("{name}", &row.name).replace("{pid}", &pid.to_string()).replace("{e}", &e)),
                    }
                }
                let p = self.procs_ui.as_mut().unwrap();
                p.confirm = None;
                if let Some(m) = &p.monitor {
                    m.refresh();
                }
            }
            ProcsAct::Group(name) => {
                p.grouped = false;
                p.filter.clone().update(cx, |f, cx| f.set_text(name, cx));
            }
            ProcsAct::Tab(i) => {
                self.page = None;
                self.show(i, window, cx);
            }
            ProcsAct::Port(port) => crate::terminal::open_url(&format!("http://localhost:{port}")),
            ProcsAct::Close => {
                self.page = None;
                if !self.tabs.is_empty() {
                    self.show(self.active.min(self.tabs.len() - 1), window, cx);
                }
            }
        }
        cx.notify();
    }

    fn procs_on(&self, act: ProcsAct, cx: &Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.procs_act(act.clone(), window, cx);
        })
    }

    /// The machine's load, the filters, the list.
    pub(super) fn procs_view(&mut self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_procs_ui(cx);
        let t = self.config.settings.language.strings();
        let waker = cx.global::<super::Shared>().waker.clone();
        let snapshot = {
            let p = self.procs_ui.as_mut().unwrap();
            let s = p.monitor.get_or_insert_with(|| Monitor::start(&waker)).snapshot();
            if !p.stopping.is_empty() {
                let alive: std::collections::HashSet<u32> = s.procs.iter().map(|p| p.pid).collect();
                p.stopping.retain(|pid, _| alive.contains(pid));
            }
            if p.confirm.is_some_and(|(_, at)| at.elapsed() > CONFIRM_FOR) {
                p.confirm = None;
            }
            // A stop that may need forcing: its button shows when the time comes.
            if let Some(at) = p.stopping.values().min() {
                waker.request_repaint_after(FORCE_AFTER.saturating_sub(at.elapsed()) + Duration::from_millis(50));
            }
            s
        };
        let header = self.procs_header(g, &snapshot, cx);
        let toolbar = self.procs_toolbar(g, cx);
        let body: AnyElement = if snapshot.generation == 0 {
            text(12.5, g.muted, t.procs_loading).into_any_element()
        } else {
            self.procs_rows(&snapshot, cx);
            self.procs_table(g, &snapshot, cx)
        };
        div()
            .size_full()
            .p(px(24.))
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().flex().flex_col().gap(px(10.)).p(px(20.)).rounded(px(14.)).bg(with_alpha_hsla(g.hover, (g.hover.a * 0.6).max(0.03))).border_1().border_color(g.edge).child(header).child(toolbar).child(body))
            .into_any_element()
    }

    fn procs_header(&self, g: &Glass, s: &Arc<Snapshot>, cx: &Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let theme = &cx.global::<crate::ui::Look>().theme;
        let mut row = div().flex().items_center().gap(px(10.)).child(icon("activity", 18., procs_orange())).child(text(19., g.text, t.procs_tool));
        if s.generation > 0 {
            let ports: usize = s.procs.iter().map(|p| p.ports.len()).sum();
            row = row.child(text(12.5, g.muted, format!("{}  ·  {}", t.procs_count.replace("{n}", &s.procs.len().to_string()), t.procs_listening.replace("{n}", &ports.to_string()))));
        }
        row = row.child(div().flex_1());
        if s.generation > 0 {
            let load = cx.global::<super::Shared>().sysmon.snapshot();
            let gpu = load.gpu.back().copied().unwrap_or(0.0);
            let ram = if s.ram_total > 0 { s.ram_used as f32 / s.ram_total as f32 } else { 0.0 };
            row = row
                .child(meter(g, "CPU", format!("{:.0} %", s.cpu), s.cpu / 100.0, g.accent))
                .child(div().w(px(6.)))
                // Read by the header's own monitor; not shown where the system won't tell it.
                .when(load.gpu_known, |d| d.child(meter(g, "GPU", format!("{gpu:.0} %"), gpu / 100.0, crate::ui::colors::hsla(theme.ansi[5]))).child(div().w(px(6.))))
                .child(meter(g, "RAM", format!("{} / {}", crate::health::bytes(s.ram_used, t.health_units), crate::health::bytes(s.ram_total, t.health_units)), ram, crate::ui::colors::hsla(theme.ansi[2])));
        }
        let disk = super::trackpage::quiet(g, "procs-disk", t.disk_title).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_disk(window, cx)));
        row.child(disk).child(super::dbpage::icon_button(g, "procs-close", "x", t.close).on_click(self.procs_on(ProcsAct::Close, cx))).into_any_element()
    }

    fn procs_toolbar(&self, g: &Glass, cx: &Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let Some(p) = self.procs_ui.as_ref() else { return div().into_any_element() };
        let check = |k: u8, label: &'static str, on: bool, tip: Option<&'static str>| {
            div()
                .id(SharedString::from(format!("procs-check-{k}")))
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .child(super::dbpage::checkbox(g, on, false))
                .child(text(12.5, g.text, label))
                .when_some(tip, |d, tip| d.tooltip(super::tree::tooltip(tip)))
                .on_click(self.procs_on(ProcsAct::Toggle(k), cx))
        };
        let filtering = !p.filter.read(cx).text().is_empty();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(14.))
            .child(div().flex().items_center().gap(px(4.)).child(div().w(px(260.)).child(super::dbpage::field_box(g, p.filter.clone()))).when(filtering, |d| d.child(super::dbpage::icon_button(g, "procs-clear", "x", t.close).on_click(self.procs_on(ProcsAct::ClearFilter, cx)))))
            .child(check(0, t.procs_mine, p.mine, Some(t.procs_mine_hint)))
            .child(check(1, t.procs_ports_only, p.ports_only, None))
            .child(check(2, t.procs_ronnie_only, p.ronnie_only, None))
            .child(check(3, t.procs_grouped, p.grouped, None))
            .into_any_element()
    }

    /// The header (a click sorts), then the rows that show.
    fn procs_table(&mut self, g: &Glass, snapshot: &Arc<Snapshot>, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let Some(p) = self.procs_ui.as_ref() else { return div().into_any_element() };
        let mut columns = vec![(Column::Pid, "PID", 70.0), (Column::Ports, t.procs_col_ports, 150.0), (Column::Cpu, "CPU", 84.0), (Column::Memory, t.procs_col_memory, 96.0), (Column::Disk, t.procs_col_disk, 96.0), (Column::Time, t.procs_col_time, 72.0)];
        let mut layout = vec![(Column::Name, t.procs_col_name, 0.0)];
        layout.append(&mut columns);
        let (sort, desc) = (p.sort, p.desc);
        let head = div()
            .h(px(24.))
            .flex_none()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(g.edge)
            .children(layout.iter().map(|&(column, title, w)| {
                let sorted = sort == column;
                let label = if sorted { format!("{}  {}", title.to_uppercase(), if desc { "▼" } else { "▲" }) } else { title.to_uppercase() };
                div()
                    .id(SharedString::from(format!("procs-sort-{}", column as u8)))
                    .h_full()
                    .flex()
                    .items_center()
                    .px(px(8.))
                    .cursor_pointer()
                    .map(|d| if w == 0.0 { d.flex_1().min_w(px(120.)) } else { d.w(px(w)).flex_none() })
                    .when(numeric(column), |d| d.justify_end().pr(px(10.)))
                    .text_size(px(11.))
                    .text_color(if sorted { g.text } else { g.muted })
                    .hover(|s| s.text_color(g.text))
                    .when(column == Column::Cpu, |d| d.tooltip(super::tree::tooltip(t.procs_cpu_hint)))
                    .child(label)
                    .on_click(self.procs_on(ProcsAct::Sort(column), cx))
            }))
            .child(div().w(px(ACTION_W)).flex_none());
        if p.rows.is_empty() {
            return div().flex().flex_col().child(head).child(div().pt(px(12.)).child(text(12.5, g.muted, t.procs_none))).into_any_element();
        }
        let rows = p.rows.clone();
        let layout = Rc::new(layout);
        let total = snapshot.ram_total;
        let list = uniform_list(
            "procs-list",
            rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                let g = cx.global::<crate::ui::Look>().glass.clone();
                range.map(|i| this.procs_row(&g, i, &rows, &layout, total, cx)).collect()
            }),
        )
        .flex_1();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(head)
            .child(
                div()
                    .id("procs-list-wrap")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .on_hover(cx.listener(|this, on: &bool, _, _| {
                        if let Some(p) = this.procs_ui.as_mut() {
                            p.hold = *on || p.confirm.is_some();
                        }
                    }))
                    .child(list),
            )
            .into_any_element()
    }

    fn procs_row(&self, g: &Glass, i: usize, rows: &Rc<Vec<Row>>, layout: &Rc<Vec<(Column, &'static str, f32)>>, ram_total: u64, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let theme = cx.global::<crate::ui::Look>().theme.clone();
        let Some(p) = self.procs_ui.as_ref() else { return div().into_any_element() };
        let row = &rows[i];
        let id = row_id(row, p.grouped);
        let selected = p.selected.as_ref() == Some(&id);
        let gid = SharedString::from(format!("procs-row-{i}"));
        let me = std::process::id();
        let mono = crate::ui::pane::mono_font();
        let tab_title = row.tab.and_then(|k| self.tabs.get(k)).map(|tab| tab.title(cx));
        let yellow = crate::ui::colors::hsla(theme.ansi[3]);
        let green = crate::ui::colors::hsla(theme.ansi[2]);
        let danger = crate::ui::colors::danger();
        let bar = |fraction: f32, color: Hsla| div().absolute().left(px(10.)).right(px(10.)).bottom(px(3.)).h(px(2.)).when(fraction > 0.002, |d| d.child(div().h_full().rounded(px(1.)).bg(with_alpha_hsla(color, 0.75)).min_w(px(1.5)).w(gpui::relative(fraction.clamp(0.0, 1.0)))));
        let mut el = div()
            .id(gid.clone())
            .group(gid.clone())
            .w_full()
            .h(px(ROW))
            .flex()
            .items_center()
            .rounded(px(5.))
            .cursor_pointer()
            .when(selected, |d| d.bg(with_alpha_hsla(g.accent, 0.18)).border_1().border_color(with_alpha_hsla(g.accent, 0.6)))
            .when(!selected && i % 2 == 1, |d| d.bg(with_alpha_hsla(g.base, 0.25)))
            .when(!selected, |d| d.hover(|s| s.bg(g.hover)))
            .on_click(self.procs_on(ProcsAct::Select(id.clone()), cx));
        for &(column, _, w) in layout.iter() {
            let cell = div().relative().h_full().flex().items_center().px(px(8.)).overflow_hidden().map(|d| if w == 0.0 { d.flex_1().min_w(px(120.)) } else { d.w(px(w)).flex_none() }).when(numeric(column), |d| d.justify_end().pr(px(10.)));
            let value = |s: String, color: Hsla| text(12., color, s).font_family(mono);
            el = el.child(match column {
                Column::Name => {
                    let name = if row.pids.len() > 1 { format!("{}  ×{}", row.name, row.pids.len()) } else { row.name.clone() };
                    let detail = if row.pids.len() > 1 {
                        t.procs_group_hint.replace("{n}", &row.pids.len().to_string())
                    } else {
                        let mut lines = vec![];
                        if !row.command.is_empty() {
                            lines.push(clip(&row.command, 600));
                        }
                        if let Some(exe) = row.exe.as_ref().filter(|e| !row.command.starts_with(e.as_str())) {
                            lines.push(exe.clone());
                        }
                        lines.join("\n")
                    };
                    let mut name_el = div().id(SharedString::from(format!("procs-name-{i}"))).min_w_0().flex_shrink().child(line(13., if row.mine { g.text } else { g.muted }, name));
                    if !detail.is_empty() {
                        name_el = name_el.tooltip(super::tree::tooltip(detail));
                    }
                    if row.pids.len() > 1 {
                        name_el = name_el.on_click(self.procs_on(ProcsAct::Group(row.name.clone()), cx));
                    }
                    cell.gap(px(10.)).child(name_el).when_some(tab_title.clone().zip(row.tab), |d: gpui::Div, (title, k)| {
                        d.child(
                            div()
                                .id(SharedString::from(format!("procs-tab-{i}")))
                                .flex_shrink()
                                .min_w_0()
                                .cursor_pointer()
                                .tooltip(super::tree::tooltip(t.procs_in_tab.replace("{t}", &title)))
                                .child(line(11.5, g.accent, format!("› {title}")).hover(|s| s.text_color(g.text)))
                                .on_click(self.procs_on(ProcsAct::Tab(k), cx)),
                        )
                    }).into_any_element()
                }
                Column::Pid => cell.child(value(if row.pids.len() > 1 { "—".into() } else { row.pids[0].to_string() }, g.muted)).into_any_element(),
                Column::Ports => cell.gap(px(4.)).children(row.ports.iter().take(4).map(|port| {
                    let color = if port.local { g.accent } else { yellow };
                    let mut tip = t.procs_open_port.replace("{p}", &port.port.to_string());
                    if !port.local {
                        tip = format!("{tip}\n{}", t.procs_port_network);
                    }
                    div()
                        .id(SharedString::from(format!("procs-port-{i}-{}", port.port)))
                        .px(px(5.))
                        .h(px(18.))
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .border_1()
                        .border_color(with_alpha_hsla(color, 0.8))
                        .hover(move |s| s.bg(with_alpha_hsla(color, 0.25)))
                        .font_family(mono)
                        .text_size(px(11.5))
                        .text_color(g.text)
                        .tooltip(super::tree::tooltip(tip))
                        .child(port.port.to_string())
                        .on_click(self.procs_on(ProcsAct::Port(port.port), cx))
                })).when(row.ports.len() > 4, |d| d.child(text(12., g.muted, "…"))).into_any_element(),
                Column::Cpu => cell.child(bar(row.cpu / 100.0, g.accent)).child(value(format!("{:.1} %", row.cpu), if row.cpu >= 0.1 { g.text } else { g.muted })).into_any_element(),
                Column::Memory => cell.child(bar(if ram_total > 0 { row.memory as f32 / ram_total as f32 } else { 0.0 }, green)).child(value(crate::health::bytes(row.memory, t.health_units), g.text)).into_any_element(),
                Column::Disk => {
                    let total = row.read + row.written;
                    let c = cell.child(value(if total == 0 { "—".into() } else { format!("{}/s", crate::health::bytes(total, t.health_units)) }, if total == 0 { g.muted } else { g.text }));
                    if total > 0 {
                        let rates = t.procs_disk_hint.replace("{r}", &crate::health::bytes(row.read, t.health_units)).replace("{w}", &crate::health::bytes(row.written, t.health_units));
                        c.id(SharedString::from(format!("procs-disk-{i}"))).tooltip(super::tree::tooltip(rates)).into_any_element()
                    } else {
                        c.into_any_element()
                    }
                }
                Column::Time => cell.child(value(duration(row.run_time, t), g.muted)).into_any_element(),
            });
        }
        // Stop: asked twice; still there a moment after, it can be killed. Not Ronnie itself.
        let asked = row.pids.iter().filter_map(|pid| p.stopping.get(pid)).min();
        let confirming = p.confirm.is_some_and(|(pid, _)| pid == row.pids[0]);
        let action: AnyElement = if row.pids.contains(&me) {
            text(11.5, g.muted, t.procs_is_ronnie).into_any_element()
        } else if let Some(at) = asked {
            if at.elapsed() < FORCE_AFTER {
                text(11.5, g.muted, t.procs_stopping).into_any_element()
            } else {
                div().id(SharedString::from(format!("procs-force-{i}"))).px(px(8.)).h(px(22.)).flex().items_center().rounded(px(5.)).bg(danger).text_size(px(12.)).text_color(gpui::white()).cursor_pointer().tooltip(super::tree::tooltip(t.procs_force_hint)).child(t.procs_force).on_click(self.procs_on(ProcsAct::Stop(i, true), cx)).into_any_element()
            }
        } else {
            let b = div().id(SharedString::from(format!("procs-stop-{i}"))).px(px(8.)).h(px(22.)).flex().items_center().rounded(px(5.)).text_size(px(12.)).cursor_pointer();
            let b = if confirming { b.bg(danger).text_color(gpui::white()).child(t.procs_confirm_stop).on_click(self.procs_on(ProcsAct::Stop(i, false), cx)) } else { b.text_color(danger).hover(|s| s.bg(g.hover)).child(t.procs_stop).on_click(self.procs_on(ProcsAct::Confirm(row.pids[0]), cx)) };
            div().when(!selected && !confirming, |d| d.opacity(0.).group_hover(gid.clone(), |s| s.opacity(1.))).child(b).into_any_element()
        };
        el.child(div().w(px(ACTION_W)).flex_none().flex().justify_end().pr(px(6.)).child(action)).into_any_element()
    }
}
