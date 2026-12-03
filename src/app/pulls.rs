//! The pull requests (GitHub) or merge requests (GitLab) of a repository, in its git view: the list (open,
//! merged, closed or all, searchable), one with its checks, description, reviews and comments, and the
//! files it changes, compared side by side like a commit's (its commits are fetched, nothing else
//! changes in the folder). Comment, approve, merge, close or reopen it, or check its branch out. Through
//! `gh` or `glab`, as the issues.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::git::{file_row, FileChange};
use super::issues::{label_chip, login, post, timestamp};
use super::*;
pub(super) use crate::forgecli::pulls::*;

/// The list is read again this often while it is shown.
const REFRESH: Duration = Duration::from_secs(60);
const ROW_H: f32 = 46.0;


enum Msg {
    List(Result<Vec<Pull>, String>),
    Detail(u64, Result<Box<Detail>, String>),
    Files(u64, Result<PrFiles, String>),
    Op(Op, Result<(), String>),
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    Open,
    Merged,
    Closed,
    All,
}

pub(super) struct Pulls {
    root: PathBuf,
    list: Option<Result<Vec<Pull>, String>>,
    list_running: bool,
    loaded_at: Option<Instant>,
    filter: Filter,
    search: String,
    selected: Option<u64>,
    detail: Option<(u64, Result<Detail, String>)>,
    files: Option<(u64, Result<PrFiles, String>)>,
    files_running: bool,
    /// The file compared (None: the conversation).
    file: Option<String>,
    /// A file just picked: the git view reads its comparison.
    file_picked: bool,
    comment: String,
    /// A merge asked for, waiting to be confirmed.
    confirm: Option<Method>,
    op_running: bool,
    /// The folder's branch changed (a branch checked out): the git view reads it again.
    moved: bool,
    notice: Option<(String, bool, Instant)>,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
}

impl Pulls {
    pub fn new(root: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            root,
            list: None,
            list_running: false,
            loaded_at: None,
            filter: Filter::Open,
            search: String::new(),
            selected: None,
            detail: None,
            files: None,
            files_running: false,
            file: None,
            file_picked: false,
            comment: String::new(),
            confirm: None,
            op_running: false,
            moved: false,
            notice: None,
            tx,
            rx,
        }
    }

    fn spawn(&self, ctx: &egui::Context, t: &'static Strings, job: impl FnOnce(&Path, &'static Strings) -> Msg + Send + 'static) {
        let (root, tx, ctx) = (self.root.clone(), self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(job(&root, t));
            ctx.request_repaint();
        });
    }

    fn load_list(&mut self, ctx: &egui::Context, t: &'static Strings) {
        if self.list_running {
            return;
        }
        self.list_running = true;
        self.loaded_at = Some(Instant::now());
        self.spawn(ctx, t, |root, t| Msg::List(read_list(root, t)));
    }

    fn select(&mut self, ctx: &egui::Context, t: &'static Strings, number: u64) {
        if self.selected != Some(number) {
            self.selected = Some(number);
            self.detail = None;
            self.files = None;
            self.file = None;
            self.comment.clear();
            self.confirm = None;
        }
        self.spawn(ctx, t, move |root, t| Msg::Detail(number, read_detail(root, number, t).map(Box::new)));
    }

    fn load_files(&mut self, ctx: &egui::Context, t: &'static Strings, detail: Detail) {
        if self.files_running {
            return;
        }
        self.files_running = true;
        let n = detail.number;
        self.spawn(ctx, t, move |root, _| Msg::Files(n, read_files(root, &detail)));
    }

    fn start(&mut self, ctx: &egui::Context, t: &'static Strings, op: Op) {
        if self.op_running {
            return;
        }
        self.op_running = true;
        self.notice = None;
        self.confirm = None;
        self.spawn(ctx, t, move |root, t| {
            let result = run_op(root, &op, t);
            Msg::Op(op, result)
        });
    }

    fn poll(&mut self, ctx: &egui::Context, t: &'static Strings) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::List(result) => {
                    self.list_running = false;
                    self.list = Some(result);
                }
                Msg::Detail(n, result) => {
                    let result = result.map(|d| *d);
                    if self.selected != Some(n) {
                        continue;
                    }
                    // Its files, read again when its branch moved.
                    if let Ok(d) = &result {
                        let stale = self.files.as_ref().is_none_or(|(m, f)| *m != n || f.as_ref().is_ok_and(|f| !d.head_oid.is_empty() && f.head != d.head_oid));
                        if stale {
                            self.load_files(ctx, t, d.clone());
                        }
                    }
                    self.detail = Some((n, result));
                }
                Msg::Files(n, result) => {
                    self.files_running = false;
                    if self.selected == Some(n) {
                        // A file gone from it: the conversation again.
                        if result.as_ref().is_ok_and(|f| self.file.as_ref().is_some_and(|p| !f.files.iter().any(|c| &c.path == p))) {
                            self.file = None;
                        }
                        self.files = Some((n, result));
                    }
                }
                Msg::Op(op, result) => {
                    self.op_running = false;
                    let n = op.number();
                    match result {
                        Ok(()) => {
                            let text = match &op {
                                Op::Comment(..) => t.pulls_commented,
                                Op::Approve(_) => t.pulls_approved_done,
                                Op::Merge(..) => t.pulls_merged_done,
                                Op::Close(_) => t.pulls_closed_done,
                                Op::Reopen(_) => t.pulls_reopened,
                                Op::Checkout(_) => t.pulls_checked_out,
                            };
                            self.notice = Some((text.replace("{n}", &n.to_string()), false, Instant::now()));
                            if matches!(op, Op::Comment(..)) {
                                self.comment.clear();
                            }
                            if matches!(op, Op::Checkout(_) | Op::Merge(..)) {
                                self.moved = true;
                            }
                            if self.selected == Some(n) {
                                self.select(ctx, t, n);
                            }
                            self.list_running = false;
                            self.load_list(ctx, t);
                        }
                        Err(e) => self.notice = Some((e, true, Instant::now())),
                    }
                }
            }
        }
    }

    /// The list, or the pull request open with its files, in `list`.
    pub fn side(&mut self, ui: &mut Ui, list: Rect, theme: &Theme, t: &'static Strings) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx, t);
        if self.loaded_at.is_none_or(|at| at.elapsed() >= REFRESH) {
            self.load_list(&ctx, t);
        }
        ctx.request_repaint_after(REFRESH);
        if self.selected.is_some() {
            self.files_ui(ui, list, theme, t);
        } else {
            self.list_ui(ui, list, theme, t);
        }
    }

    /// The conversation of the pull request open, in `view` (a file of it shows through the git view).
    pub fn main(&mut self, ui: &mut Ui, view: Rect, theme: &Theme, t: &'static Strings) {
        self.poll(&ui.ctx().clone(), t);
        self.view_ui(ui, view, theme, t);
    }

    /// The file compared, if one is: the commits it is compared between, and the file.
    pub fn shown_file(&self) -> Option<(String, String, FileChange)> {
        let path = self.file.as_ref()?;
        let (_, Ok(f)) = self.files.as_ref().filter(|(n, _)| Some(*n) == self.selected)? else { return None };
        let change = f.files.iter().find(|c| &c.path == path)?;
        Some((f.head.clone(), f.base.clone(), change.clone()))
    }

    /// A file was just picked (its comparison is to be read).
    pub fn take_file_picked(&mut self) -> bool {
        std::mem::take(&mut self.file_picked)
    }

    /// The folder's branch changed.
    pub fn take_moved(&mut self) -> bool {
        std::mem::take(&mut self.moved)
    }

    /// The pull request shown ("#12"), or its file's name.
    pub fn picked(&self) -> Option<String> {
        let n = self.selected?;
        Some(match &self.file {
            Some(p) => p.rsplit('/').next().unwrap_or(p).to_owned(),
            None => format!("#{n}"),
        })
    }

    pub fn unpick(&mut self) {
        self.selected = None;
        self.file = None;
    }

    pub fn number(&self) -> Option<u64> {
        self.selected
    }

    fn list_ui(&mut self, ui: &mut Ui, rect: Rect, theme: &Theme, t: &'static Strings) {
        let ctx = ui.ctx().clone();
        let mut panel = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(6.0, 0.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        let filters = [(Filter::Open, t.issues_open), (Filter::Merged, t.pulls_merged), (Filter::Closed, t.issues_closed), (Filter::All, t.issues_all)];
        let mut refresh = false;
        panel.horizontal(|ui| {
            let labels: Vec<&str> = filters.iter().map(|x| x.1).collect();
            if let Some(i) = super::segmented::segmented(ui, theme, super::segmented::HEIGHT, &labels, filters.iter().position(|x| x.0 == self.filter)) {
                self.filter = filters[i].0;
            }
        });
        panel.add_space(2.0);
        panel.horizontal(|ui| {
            let tools_w = 30.0 + if self.list_running { 18.0 } else { 0.0 };
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(t.pulls_search).desired_width((ui.available_width() - tools_w).max(60.0)).margin(Vec2::new(6.0, 4.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                refresh |= ui.add(egui::Button::new(egui::RichText::new("↻").size(14.0)).frame_when_inactive(false)).on_hover_text(t.git_refresh).clicked();
                if self.list_running {
                    ui.add(egui::Spinner::new().size(12.0));
                }
            });
        });
        if refresh {
            self.load_list(&ctx, t);
        }
        panel.add_space(4.0);
        let pulls = match &self.list {
            None => {
                super::loading::inline(&mut panel, theme, t.pulls_loading);
                return;
            }
            Some(Err(e)) => {
                panel.add(egui::Label::new(egui::RichText::new(e).size(12.0).color(theme.ansi[1])).wrap());
                return;
            }
            Some(Ok(pulls)) => pulls,
        };
        let needle = self.search.trim().to_lowercase();
        let number = needle.trim_start_matches(['#', '!']).parse::<u64>().ok();
        let shown: Vec<&Pull> = pulls
            .iter()
            .filter(|p| match self.filter {
                Filter::Open => p.state.open(),
                Filter::Merged => p.state == State::Merged,
                Filter::Closed => p.state == State::Closed,
                Filter::All => true,
            })
            .filter(|p| {
                needle.is_empty()
                    || Some(p.number) == number
                    || p.title.to_lowercase().contains(&needle)
                    || p.head.to_lowercase().contains(&needle)
                    || p.labels.iter().any(|l| l.name.to_lowercase().contains(&needle))
                    || login(&p.author).to_lowercase().contains(&needle)
            })
            .collect();
        if shown.is_empty() {
            panel.label(egui::RichText::new(t.pulls_empty).size(12.5).color(theme.text_muted));
            return;
        }
        let mut picked = None;
        panel.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().id_salt(("pulls", &self.root)).auto_shrink(false).show_rows(&mut panel, ROW_H, shown.len(), |ui, range| {
            for pull in &shown[range] {
                if pull_row(ui, pull, theme, t) {
                    picked = Some(pull.number);
                }
            }
        });
        if let Some(n) = picked {
            self.select(&ctx, t, n);
        }
    }

    /// The pull request open: back to the list, its title and branches, its conversation and its files.
    fn files_ui(&mut self, ui: &mut Ui, rect: Rect, theme: &Theme, t: &'static Strings) {
        let Some(number) = self.selected else { return };
        let mut panel = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(6.0, 0.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        let listed = self.list.as_ref().and_then(|l| l.as_ref().ok()).and_then(|l| l.iter().find(|p| p.number == number)).cloned();
        let detail = self.detail.as_ref().and_then(|(_, d)| d.as_ref().ok());
        let title = detail.map(|d| d.title.clone()).or_else(|| listed.as_ref().map(|p| p.title.clone())).unwrap_or_default();
        let state = detail.map(|d| d.state).or(listed.as_ref().map(|p| p.state));
        let branches = detail.map(|d| (d.head.clone(), d.base.clone())).or_else(|| listed.as_ref().map(|p| (p.head.clone(), p.base.clone())));
        let (mut back, mut conversation, mut picked) = (false, false, None);
        egui::ScrollArea::vertical().id_salt(("pull-files", &self.root, number)).auto_shrink(false).show(&mut panel, |ui| {
            if ui.add(egui::Button::new(egui::RichText::new(format!("←  {}", t.pulls_back)).size(12.5)).frame_when_inactive(false)).clicked() {
                back = true;
            }
            ui.add_space(6.0);
            ui.add(egui::Label::new(egui::RichText::new(&title).size(13.5).strong().color(theme.text)).wrap());
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if let Some(s) = state {
                    ui.label(egui::RichText::new(s.label(t)).size(11.5).color(s.color(theme)).strong());
                }
                ui.label(egui::RichText::new(format!("#{number}")).size(11.5).color(theme.text_muted));
            });
            if let Some((head, base)) = &branches {
                ui.add(egui::Label::new(egui::RichText::new(format!("{head}  →  {base}")).monospace().size(11.5).color(theme.accent)).truncate()).on_hover_text(format!("{head} → {base}"));
            }
            ui.add_space(6.0);
            ui.separator();
            // The conversation, as a row above the files.
            let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
            let on = self.file.is_none();
            if on || resp.hovered() {
                ui.painter().rect_filled(row, 5.0, if on { theme.tab_active } else { theme.tab_hover });
            }
            ui.painter().text(Pos2::new(row.min.x + 14.0, row.center().y), Align2::CENTER_CENTER, "💬", FontId::proportional(12.0), theme.accent);
            ui.painter().text(Pos2::new(row.min.x + 28.0, row.center().y), Align2::LEFT_CENTER, t.pulls_conversation, FontId::proportional(13.0), if on { theme.text } else { theme.fg });
            conversation = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
            ui.add_space(4.0);
            match self.files.as_ref().filter(|(n, _)| *n == number) {
                None => super::loading::inline(ui, theme, t.pulls_files_loading),
                Some((_, Err(e))) => {
                    ui.add(egui::Label::new(egui::RichText::new(e).size(12.0).color(theme.ansi[1])).wrap());
                }
                Some((_, Ok(f))) => {
                    ui.label(egui::RichText::new(t.git_commit_files.replace("{n}", &f.files.len().to_string())).size(11.5).color(theme.text_muted));
                    ui.add_space(2.0);
                    for change in &f.files {
                        if file_row(ui, change, self.file.as_ref() == Some(&change.path), theme, t) {
                            picked = Some(change.path.clone());
                        }
                    }
                }
            }
        });
        if back {
            self.unpick();
        } else if conversation {
            self.file = None;
        } else if let Some(path) = picked.filter(|p| self.file.as_ref() != Some(p)) {
            self.file = Some(path);
            self.file_picked = true;
        }
    }

    fn view_ui(&mut self, ui: &mut Ui, view: Rect, theme: &Theme, t: &'static Strings) {
        let ctx = ui.ctx().clone();
        if self.notice.as_ref().is_some_and(|(_, failed, at)| !failed && at.elapsed() > Duration::from_secs(5)) {
            self.notice = None;
        }
        let mut page = ui.new_child(egui::UiBuilder::new().max_rect(view.shrink2(Vec2::new(22.0, 16.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        if let Some((text, failed, _)) = self.notice.clone() {
            let color = if failed { theme.ansi[1] } else { theme.ansi[2] };
            Frame::NONE.fill(color.gamma_multiply(0.12)).corner_radius(6.0).inner_margin(egui::Margin::symmetric(10, 6)).show(&mut page, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(egui::RichText::new(text).size(12.5).color(color)).wrap());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new("×").frame_when_inactive(false)).clicked() {
                            self.notice = None;
                        }
                    });
                });
            });
            page.add_space(10.0);
            if !failed {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
        let Some(number) = self.selected else {
            ui.painter().text(view.center(), Align2::CENTER_CENTER, t.pulls_pick, FontId::proportional(14.0), theme.text_muted);
            return;
        };
        let d = match self.detail.as_ref().filter(|(n, _)| *n == number) {
            None => {
                super::loading::screen(ui, view, theme, &t.pulls_loading_one.replace("{n}", &number.to_string()), None, None);
                return;
            }
            Some((_, Err(e))) => {
                page.add(egui::Label::new(egui::RichText::new(e).size(13.0).color(theme.ansi[1])).wrap());
                return;
            }
            Some((_, Ok(d))) => d.clone(),
        };
        let gitlab = d.url.contains("/-/merge_requests/");
        let mut op = None;

        // Title, state, who opened it and when, its branches and size, labels.
        page.add(egui::Label::new(egui::RichText::new(&d.title).size(19.0).strong().color(theme.text)).wrap());
        page.add_space(6.0);
        page.horizontal_wrapped(|ui| {
            let color = d.state.color(theme);
            Frame::NONE.fill(color.gamma_multiply(0.18)).corner_radius(10.0).inner_margin(egui::Margin::symmetric(9, 2)).show(ui, |ui| {
                ui.label(egui::RichText::new(d.state.label(t)).size(12.0).color(color).strong());
            });
            ui.label(egui::RichText::new(format!("#{}  ·  {}  ·  {}", d.number, login(&d.author), super::git::ago(timestamp(&d.created_at), t))).size(12.0).color(theme.text_muted));
            let decision = match d.decision.as_str() {
                "APPROVED" => Some((t.pulls_approved, theme.ansi[2])),
                "CHANGES_REQUESTED" => Some((t.pulls_changes_requested, theme.ansi[1])),
                "REVIEW_REQUIRED" if d.state.open() => Some((t.pulls_review_required, theme.ansi[3])),
                _ => None,
            };
            if let Some((text, color)) = decision {
                ui.label(egui::RichText::new(format!("·  {text}")).size(12.0).color(color));
            }
            for label in &d.labels {
                label_chip(ui, label, theme);
            }
        });
        page.add_space(4.0);
        page.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(format!("{}  →  {}", d.head, d.base)).monospace().size(12.0).color(theme.accent));
            if d.added + d.removed > 0 {
                ui.label(egui::RichText::new(format!("+{}", d.added)).monospace().size(12.0).color(theme.ansi[2]));
                ui.label(egui::RichText::new(format!("−{}", d.removed)).monospace().size(12.0).color(theme.ansi[1]));
            }
            if d.conflicts && d.state.open() {
                ui.label(egui::RichText::new(format!("⚠  {}", t.pulls_conflicts.replace("{base}", &d.base))).size(12.0).color(theme.ansi[3]));
            }
        });
        page.add_space(8.0);

        // What can be done with it.
        page.horizontal_wrapped(|ui| {
            let web = if gitlab { t.issues_open_gitlab } else { t.issues_open_web };
            if ui.button(web).clicked() && d.url.starts_with("https://") {
                crate::terminal::open_url(&d.url);
            }
            let idle = !self.op_running;
            if ui.add_enabled(idle, egui::Button::new(t.pulls_checkout)).on_hover_text(t.pulls_checkout_hint.replace("{branch}", &d.head)).clicked() {
                op = Some(Op::Checkout(number));
            }
            if d.state.open() {
                if ui.add_enabled(idle, egui::Button::new(format!("✓  {}", t.pulls_approve))).clicked() {
                    op = Some(Op::Approve(number));
                }
                ui.add_enabled_ui(idle && d.state == State::Open, |ui| {
                    ui.menu_button(format!("⤵  {}", t.pulls_merge), |ui| {
                        ui.set_min_width(220.0);
                        let methods: &[(Method, &str)] = if gitlab {
                            &[(Method::Squash, t.pulls_merge_squash), (Method::Merge, t.pulls_merge_commit)]
                        } else {
                            &[(Method::Squash, t.pulls_merge_squash), (Method::Merge, t.pulls_merge_commit), (Method::Rebase, t.pulls_merge_rebase)]
                        };
                        for (method, label) in methods {
                            if ui.button(*label).clicked() {
                                self.confirm = Some(*method);
                                ui.close();
                            }
                        }
                    });
                });
            }
            let (text, action) = if d.state.open() { (t.pulls_close, Op::Close(number)) } else { (t.pulls_reopen, Op::Reopen(number)) };
            if d.state != State::Merged && ui.add_enabled(idle, egui::Button::new(text)).clicked() {
                op = Some(action);
            }
            if self.op_running {
                ui.add(egui::Spinner::new().size(14.0));
            }
        });
        if let Some(method) = self.confirm {
            page.add_space(8.0);
            let color = theme.ansi[5];
            Frame::NONE.fill(color.gamma_multiply(0.12)).corner_radius(6.0).inner_margin(egui::Margin::symmetric(10, 6)).show(&mut page, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let how = match method {
                        Method::Squash => t.pulls_merge_squash,
                        Method::Merge => t.pulls_merge_commit,
                        Method::Rebase => t.pulls_merge_rebase,
                    };
                    ui.label(egui::RichText::new(t.pulls_merge_confirm.replace("{n}", &number.to_string()).replace("{base}", &d.base).replace("{how}", how)).size(12.5).color(theme.text));
                    if ui.button(egui::RichText::new(t.pulls_merge).strong()).clicked() {
                        op = Some(Op::Merge(number, method));
                    }
                    if ui.button(t.cancel).clicked() {
                        self.confirm = None;
                    }
                });
            });
        }
        page.add_space(8.0);

        // The checks of its last commit.
        if !d.checks.is_empty() {
            let failed = d.checks.iter().filter(|c| c.state == Check::Failed).count();
            let pending = d.checks.iter().filter(|c| c.state == Check::Pending).count();
            let summary = if failed > 0 {
                (t.pulls_checks_failed.replace("{n}", &failed.to_string()), theme.ansi[1])
            } else if pending > 0 {
                (t.pulls_checks_pending.replace("{n}", &pending.to_string()), theme.ansi[3])
            } else {
                (t.pulls_checks_passed.to_owned(), theme.ansi[2])
            };
            egui::CollapsingHeader::new(egui::RichText::new(summary.0).size(12.5).color(summary.1)).id_salt(("pull-checks", number)).default_open(failed > 0).show(&mut page, |ui| {
                for c in &d.checks {
                    ui.horizontal(|ui| {
                        let (mark, color) = match c.state {
                            Check::Passed => ("✓", theme.ansi[2]),
                            Check::Failed => ("✕", theme.ansi[1]),
                            Check::Pending => ("●", theme.ansi[3]),
                            Check::Skipped => ("–", theme.text_muted),
                        };
                        ui.label(egui::RichText::new(mark).size(12.0).color(color));
                        let name = egui::RichText::new(&c.name).size(12.5).color(theme.fg);
                        if c.url.starts_with("https://") {
                            if ui.add(egui::Label::new(name).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&c.url).clicked() {
                                crate::terminal::open_url(&c.url);
                            }
                        } else {
                            ui.label(name);
                        }
                    });
                }
            });
            page.add_space(4.0);
        }
        page.separator();

        // The description, the comments and reviews, then a comment to add at the bottom.
        let composer_h = 118.0;
        let height = (page.available_height() - composer_h).max(80.0);
        egui::ScrollArea::vertical().id_salt(("pull", &self.root, number)).max_height(height).auto_shrink([false, true]).show(&mut page, |ui| {
            ui.set_width(ui.available_width());
            let body = d.body.trim();
            post(ui, login(&d.author), &d.created_at, if body.is_empty() { None } else { Some(body) }, theme, t);
            for e in &d.entries {
                let who = match e.review.as_deref() {
                    Some("APPROVED") => format!("{}  ·  ✓ {}", e.author, t.pulls_review_approved),
                    Some("CHANGES_REQUESTED") => format!("{}  ·  ✕ {}", e.author, t.pulls_review_changes),
                    Some("DISMISSED") => format!("{}  ·  {}", e.author, t.pulls_review_dismissed),
                    _ => e.author.clone(),
                };
                let body = e.body.trim();
                if body.is_empty() {
                    // An approval without a word: one line.
                    ui.label(egui::RichText::new(format!("{who}  ·  {}", super::git::ago(timestamp(&e.at), t))).size(12.0).color(theme.text_muted));
                    ui.add_space(8.0);
                } else {
                    post(ui, &who, &e.at, Some(body), theme, t);
                }
            }
        });
        page.add_space(8.0);
        page.add(egui::TextEdit::multiline(&mut self.comment).hint_text(t.issues_comment_hint).desired_rows(3).desired_width(f32::INFINITY).margin(Vec2::new(8.0, 6.0)));
        page.add_space(6.0);
        page.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            let ready = !self.comment.trim().is_empty() && !self.op_running;
            if ui.add_enabled(ready, egui::Button::new(t.issues_comment)).clicked() {
                op = Some(Op::Comment(number, self.comment.trim().to_owned()));
            }
        });
        if let Some(op) = op {
            self.start(&ctx, t, op);
        }
    }
}

/// A pull request in the list: its state, number and title; below, its branch, author and age.
fn pull_row(ui: &mut Ui, pull: &Pull, theme: &Theme, t: &Strings) -> bool {
    let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(row.shrink2(Vec2::new(0.0, 1.0)), 5.0, theme.tab_hover);
    }
    let painter = ui.painter_at(row);
    let color = pull.state.color(theme);
    // Two commits joined: the branch, filled once merged.
    let (top, bottom) = (Pos2::new(row.min.x + 11.0, row.min.y + 10.0), Pos2::new(row.min.x + 11.0, row.min.y + 21.0));
    painter.line_segment([top, bottom], Stroke::new(1.4, color));
    painter.circle_filled(top, 2.6, color);
    if pull.state == State::Merged {
        painter.circle_filled(bottom, 2.6, color);
    } else {
        painter.circle_stroke(bottom, 2.4, Stroke::new(1.3, color));
    }
    let left = row.min.x + 24.0;
    let right = row.max.x - 6.0;
    let y = row.min.y + 15.0;
    let mut job = egui::text::LayoutJob::default();
    job.append(&format!("#{}  ", pull.number), 0.0, egui::TextFormat::simple(FontId::monospace(11.5), theme.text_muted));
    if pull.state == State::Draft {
        job.append(&format!("{}  ", t.pulls_state_draft), 0.0, egui::TextFormat::simple(FontId::proportional(11.5), theme.text_muted));
    }
    job.append(&pull.title, 0.0, egui::TextFormat::simple(FontId::proportional(13.0), theme.fg));
    job.wrap = egui::text::TextWrapping::truncate_at_width(right - left);
    let galley = painter.layout_job(job);
    painter.galley(Pos2::new(left, y - galley.size().y / 2.0), galley, theme.text);
    let mut job = egui::text::LayoutJob::default();
    job.append(&pull.head, 0.0, egui::TextFormat::simple(FontId::monospace(11.0), theme.accent.gamma_multiply(0.85)));
    job.append(&format!("  ·  {}  ·  {}", login(&pull.author), super::git::ago(timestamp(&pull.created_at), t)), 0.0, egui::TextFormat::simple(FontId::proportional(11.5), theme.text_muted));
    job.wrap = egui::text::TextWrapping::truncate_at_width(right - left);
    let galley = painter.layout_job(job);
    painter.galley(Pos2::new(left, row.min.y + 32.0 - galley.size().y / 2.0), galley, theme.text_muted);
    resp.on_hover_text(format!("{}\n{} → {}", pull.title, pull.head, pull.base)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
