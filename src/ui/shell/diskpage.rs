//! The disk's page, from the header's disk gauge (or the processes' page): what takes the room, folder
//! by folder, or the biggest files. Walked only when asked; the last result is kept and shown with its
//! date, to be asked anew. The walk is `crate::diskscan`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use gpui::{AnyElement, ClickEvent, Context, SharedString, Window, div, prelude::*, px, uniform_list};

use super::procspage::procs_orange;
use super::trackpage::{line, primary, quiet, text};
use super::{Page, Shared, Shell, with_alpha_hsla};
use crate::diskscan::Scan;
use crate::ui::colors::Glass;
use crate::ui::icons::icon;

const ROW: f32 = 32.0;

/// What the page shows in this window.
#[derive(Default)]
pub(super) struct DiskUi {
    root: Option<PathBuf>,
    /// The folder shown, by its names from the root: found again after a new scan.
    at: Vec<String>,
    biggest: bool,
}

/// A line: something kept by name, or the small rest of the folder.
enum Row {
    Node(usize),
    Rest(u64, u64),
}

fn home() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf())
}

/// "4 512 300".
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    out
}

impl Shell {
    pub(super) fn open_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Some(Page::Notes) {
            cx.global_mut::<Shared>().notes.flush();
        }
        let shared = cx.global::<Shared>();
        shared.disk.open(&shared.waker);
        self.settings_page = None;
        self.page = Some(Page::Disk);
        window.focus(&self.focus);
        cx.notify();
    }

    fn disk_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.disk_ui.root = Some(root);
        self.disk_ui.at.clear();
        cx.notify();
    }

    fn disk_scan(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let shared = cx.global::<Shared>();
        shared.disk.start(root, !shared.read_only, &shared.waker);
        cx.notify();
    }

    pub(super) fn disk_view(&mut self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let state = cx.global::<Shared>().disk.state();
        let load = cx.global::<Shared>().sysmon.snapshot();
        // The disks, the home folder, then the folders scanned before.
        let mut roots: Vec<PathBuf> = load.disks.iter().map(|d| PathBuf::from(&d.mount)).collect();
        roots.extend(home());
        roots.extend(state.scans.iter().map(|s| s.root.clone()));
        roots.extend(state.run.iter().map(|r| r.root.clone()));
        roots.extend(self.disk_ui.root.clone());
        let mut seen = std::collections::HashSet::new();
        roots.retain(|r| seen.insert(r.clone()));
        // The last one scanned first shown, else the first disk.
        let root = self.disk_ui.root.clone().or_else(|| state.run.as_ref().map(|r| r.root.clone())).or_else(|| state.scans.first().map(|s| s.root.clone())).or_else(|| roots.first().cloned());
        let scan = root.as_ref().and_then(|r| state.scans.iter().find(|s| s.root == *r)).cloned();
        let size = |n: u64| crate::health::bytes(n, t.health_units);

        let mut header = div().flex().items_center().gap(px(10.)).child(icon("database", 18., procs_orange())).child(text(19., g.text, t.disk_title));
        if let Some(s) = &scan {
            header = header.child(line(12.5, g.muted, format!("{}  ·  {}  ·  {}", size(s.nodes[0].size), t.disk_files.replace("{n}", &grouped(s.nodes[0].files)), t.disk_scanned.replace("{t}", &crate::i18n::ago(s.at, t)))));
        }
        header = header.child(div().flex_1());
        if state.run.is_some() {
            // One at a time: the one going on can be stopped from any root.
            header = header.child(quiet(g, "disk-cancel", t.cancel).on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                cx.global::<Shared>().disk.cancel();
                cx.notify();
            })));
        } else if let Some(root) = root.clone().filter(|_| state.loaded) {
            let label = if scan.is_some() { t.disk_refresh } else { t.disk_scan };
            header = header.child(primary(g, "disk-scan", label).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.disk_scan(root.clone(), cx))));
        }
        header = header.child(super::dbpage::icon_button(g, "disk-close", "x", t.close).on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
            this.page = None;
            if !this.tabs.is_empty() {
                this.show(this.active.min(this.tabs.len() - 1), window, cx);
            }
            cx.notify();
        })));

        let mut chips = div().flex().flex_wrap().items_center().gap(px(8.));
        for (i, r) in roots.iter().enumerate() {
            let label = match load.disks.iter().find(|d| Path::new(&d.mount) == r) {
                Some(d) => format!("{} {}  ·  {} / {}", t.procs_col_disk, d.mount, size(d.used), size(d.total)),
                None if home().as_ref() == Some(r) => t.disk_home.to_owned(),
                None => super::tidy_path(r),
            };
            let to = r.clone();
            chips = chips.child(super::dbpage::toggle_chip(g, ("disk-root", i), &label, root.as_ref() == Some(r)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.disk_root(to.clone(), cx))));
        }
        chips = chips.child(super::dbpage::chip(g, "disk-pick", t.disk_pick).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.pick_folder(|this, folder, cx| this.disk_root(folder, cx), cx))));

        let mut page = div().flex_1().min_h_0().flex().flex_col().gap(px(10.)).p(px(20.)).rounded(px(14.)).bg(with_alpha_hsla(g.hover, (g.hover.a * 0.6).max(0.03))).border_1().border_color(g.edge).child(header).child(chips);
        if let Some(run) = &state.run {
            let done = t.disk_running.replace("{p}", &super::tidy_path(&run.root)).replace("{n}", &grouped(run.files.load(Ordering::Relaxed))).replace("{s}", &size(run.bytes.load(Ordering::Relaxed)));
            page = page.child(div().flex().items_center().gap(px(8.)).child(icon("refresh", 13., g.accent)).child(line(12.5, g.text, done)));
        }
        if let Some((_, e)) = state.error.as_ref().filter(|(r, _)| root.as_ref() == Some(r)) {
            page = page.child(text(12.5, crate::ui::colors::danger(), t.disk_failed.replace("{e}", e)));
        }
        page = match scan {
            Some(scan) => page.child(self.disk_result(g, scan, cx)),
            None if state.loaded && state.run.is_none() => page.child(text(12.5, g.muted, t.disk_none)),
            None => page,
        };
        div().size_full().p(px(24.)).flex().flex_col().child(page).into_any_element()
    }

    /// The path, then the folder's lines or the biggest files.
    fn disk_result(&mut self, g: &Glass, scan: Arc<Scan>, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        // Gone since the last scan: the nearest folder still there.
        let (at, found) = scan.find(&self.disk_ui.at);
        self.disk_ui.at.truncate(found);
        let biggest = self.disk_ui.biggest;
        let mode = |id: &'static str, label: &'static str, on: bool| super::dbpage::toggle_chip(g, id, label, biggest == on).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.disk_ui.biggest = on;
            cx.notify();
        }));
        let mut bar = div().flex().flex_wrap().items_center().gap(px(6.)).child(mode("disk-folders", t.disk_folders, false)).child(mode("disk-biggest", t.disk_biggest, true)).child(div().w(px(8.)));
        if !biggest {
            let names = self.disk_ui.at.clone();
            for i in 0..=names.len() {
                let label = if i == 0 { super::tidy_path(&scan.root) } else { names[i - 1].clone() };
                let last = i == names.len();
                bar = bar.when(i > 0, |d| d.child(icon("chevron-right", 11., g.muted))).child(
                    div().id(("disk-crumb", i)).text_size(px(12.5)).text_color(if last { g.text } else { g.muted }).cursor_pointer().hover(|s| s.text_color(g.accent)).child(label).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.disk_ui.at.truncate(i);
                        cx.notify();
                    })),
                );
            }
        }
        if scan.denied > 0 {
            let tip = if cfg!(target_os = "macos") { t.disk_denied_mac } else { t.disk_denied_hint };
            bar = bar.child(div().flex_1()).child(div().id("disk-denied").tooltip(super::tree::tooltip(tip)).child(text(12., g.muted, t.disk_denied.replace("{n}", &grouped(scan.denied)))));
        }
        let rows: Vec<Row> = if biggest {
            scan.biggest.iter().map(|&i| Row::Node(i as usize)).collect()
        } else {
            let kids = scan.kids(at);
            let (size, files) = kids.clone().fold((0, 0), |(s, f), k| (s + scan.nodes[k].size, f + scan.nodes[k].files));
            let rest = (scan.nodes[at].size.saturating_sub(size), scan.nodes[at].files.saturating_sub(files));
            kids.map(Row::Node).chain((rest.1 > 0).then_some(Row::Rest(rest.0, rest.1))).collect()
        };
        // The bars: a share of the folder; of the biggest one among files.
        let whole = if biggest { scan.biggest.first().map_or(0, |&i| scan.nodes[i as usize].size) } else { scan.nodes[at].size };
        let body: AnyElement = if rows.is_empty() {
            text(12.5, g.muted, t.disk_empty).into_any_element()
        } else {
            uniform_list(
                // A folder of its own each time: shown from its top.
                SharedString::from(format!("disk-list-{biggest}-{}-{at}", scan.at)),
                rows.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                    let g = cx.global::<crate::ui::Look>().glass.clone();
                    range.map(|i| this.disk_row(&g, i, &rows[i], &scan, whole, biggest, cx)).collect()
                }),
            )
            .flex_1()
            .into_any_element()
        };
        div().flex_1().min_h_0().flex().flex_col().gap(px(10.)).child(bar).child(body).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn disk_row(&self, g: &Glass, i: usize, row: &Row, scan: &Arc<Scan>, whole: u64, biggest: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let mono = crate::ui::pane::mono_font();
        let (name, size, files, dir, node) = match row {
            Row::Node(k) => {
                let n = &scan.nodes[*k];
                (n.name.clone(), n.size, n.files, n.dir, Some(*k))
            }
            Row::Rest(size, files) => (t.disk_rest.to_owned(), *size, *files, false, None),
        };
        let share = if whole == 0 { 0.0 } else { size as f32 / whole as f32 };
        let group = SharedString::from(format!("disk-row-{i}"));
        let mut el = div()
            .id(group.clone())
            .group(group.clone())
            .w_full()
            .h(px(ROW))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(5.))
            .when(i % 2 == 1, |d| d.bg(with_alpha_hsla(g.base, 0.25)))
            .hover(|s| s.bg(g.hover))
            .child(icon(if dir { "folder" } else if node.is_some() { "file" } else { "more" }, 15., if dir { g.accent } else { g.muted }));
        // The file's folder beside its name, among the biggest.
        let mut label = div().flex_1().min_w_0().flex().items_center().gap(px(10.)).child(line(13., if node.is_some() { g.text } else { g.muted }, name).flex_shrink());
        if biggest && let Some(k) = node {
            label = label.child(line(11.5, g.muted, super::tidy_path(&scan.path(scan.nodes[k].parent as usize))).flex_shrink());
        }
        el = el.child(label);
        if let Some(k) = node {
            let path = scan.path(k);
            el = el.child(div().opacity(0.).group_hover(group, |s| s.opacity(1.)).child(super::dbpage::icon_button(g, ("disk-reveal", i), "folder-open", t.disk_reveal).on_click(move |_, _, cx| {
                cx.stop_propagation();
                crate::config::reveal(&path);
            })));
        }
        el = el
            .when(!biggest, |d| d.child(text(11.5, g.muted, if dir || node.is_none() { t.disk_files.replace("{n}", &grouped(files)) } else { String::new() }).w(px(130.)).flex_none().flex().justify_end()))
            .child(div().w(px(140.)).flex_none().h(px(6.)).rounded(px(3.)).bg(g.hover).child(div().h_full().rounded(px(3.)).bg(procs_orange()).min_w(px(1.5)).w(gpui::relative(share.clamp(0.0, 1.0)))))
            .when(!biggest, |d| d.child(text(12., g.muted, format!("{:.0} %", share * 100.0)).font_family(mono).w(px(46.)).flex_none().flex().justify_end()))
            .child(text(12., g.text, crate::health::bytes(size, t.health_units)).font_family(mono).w(px(80.)).flex_none().flex().justify_end());
        if let Some(k) = node.filter(|_| dir) {
            let names = scan.names(k);
            el = el.cursor_pointer().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.disk_ui.at = names.clone();
                cx.notify();
            }));
        }
        el.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn groups_thousands() {
        assert_eq!(super::grouped(7), "7");
        assert_eq!(super::grouped(4512300), "4\u{202f}512\u{202f}300");
    }
}
