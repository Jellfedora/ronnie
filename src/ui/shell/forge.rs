//! The GitHub or GitLab issues and pull requests of a repository, under the island's « Git »: the list
//! (filtered, searchable) in the island, the one picked in place of the terminals (its conversation, what
//! can be done with it, a comment to add); a pull request's files are compared like a commit's. Through
//! `gh` or `glab` (see forgecli). See app/issues.rs and app/pulls.rs for egui's.

use std::path::Path;
use std::time::{Duration, Instant};

use gpui::{AnyElement, ClickEvent, Context, Entity, FontWeight, Hsla, Subscription, Window, div, prelude::*, px};

use super::tree::tooltip;
use super::{Shell, with_alpha_hsla};
use crate::forgecli::issues::{self, Label, is_open, login, timestamp};
use crate::forgecli::pulls::{self, Check, Method, PrFiles, State};
use crate::gitcore::{FileChange, ago};
use crate::i18n::Strings;
use crate::ui::Look;
use crate::ui::colors::{Glass, danger, hsla};
use crate::ui::field::{Field, FieldEvent};
use crate::ui::icons::icon;
use crate::ui::selecttext::SelectText;
use crate::ui::textarea::{AreaEvent, TextArea};

/// The lists are read again this often while they show (others may open issues meanwhile).
const REFRESH: Duration = Duration::from_secs(60);
const ROW_H: f32 = 46.;

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    Open,
    Merged,
    Closed,
    All,
}

/// What comes back from `gh` or `glab`.
pub(super) enum Msg {
    IssueList(Result<Vec<issues::Issue>, String>),
    IssueDetail(u64, Result<issues::Detail, String>),
    IssueOp(issues::Op, Result<u64, String>),
    PullList(Result<Vec<pulls::Pull>, String>),
    PullDetail(u64, Result<Box<pulls::Detail>, String>),
    PullFiles(u64, Result<PrFiles, String>),
    PullOp(pulls::Op, Result<(), String>),
}

/// A new issue being written.
struct Draft {
    title: Entity<Field>,
    body: Entity<TextArea>,
    _subs: [Subscription; 2],
}

pub(super) struct Issues {
    list: Option<Result<Vec<issues::Issue>, String>>,
    list_running: bool,
    loaded_at: Option<Instant>,
    filter: Filter,
    search: Entity<Field>,
    selected: Option<u64>,
    detail: Option<(u64, Result<issues::Detail, String>)>,
    draft: Option<Draft>,
    comment: Entity<TextArea>,
    op_running: bool,
    /// What the last change gave (true: failed).
    notice: Option<(String, bool, Instant)>,
    _subs: [Subscription; 2],
}

pub(super) struct Pulls {
    list: Option<Result<Vec<pulls::Pull>, String>>,
    list_running: bool,
    loaded_at: Option<Instant>,
    filter: Filter,
    search: Entity<Field>,
    selected: Option<u64>,
    detail: Option<(u64, Result<pulls::Detail, String>)>,
    files: Option<(u64, Result<PrFiles, String>)>,
    files_running: bool,
    /// The file compared (None: the conversation).
    file: Option<String>,
    comment: Entity<TextArea>,
    /// The ways to merge shown, and the one asked for, waiting to be confirmed.
    merge_open: bool,
    confirm: Option<Method>,
    /// The checks unfolded (None: as their state has it).
    checks_open: Option<bool>,
    op_running: bool,
    notice: Option<(String, bool, Instant)>,
    _subs: [Subscription; 2],
}

/// A text area for a comment (⌘ Enter sends it).
fn comment_area(t: &'static Strings, cx: &mut Context<Shell>) -> Entity<TextArea> {
    cx.new(|cx| {
        let mut a = TextArea::new(t.issues_comment_hint, cx);
        a.auto_height = Some((3, 8));
        a
    })
}

impl Issues {
    pub(super) fn new(root: &Path, t: &'static Strings, cx: &mut Context<Shell>) -> Self {
        let search = cx.new(|cx| Field::new(t.issues_search, cx));
        let comment = comment_area(t, cx);
        let s1 = cx.subscribe(&search, |_, _, _: &FieldEvent, cx| cx.notify());
        let r = root.to_path_buf();
        let s2 = cx.subscribe(&comment, move |this, area, ev: &AreaEvent, cx| {
            if let AreaEvent::Submit = ev {
                let text = area.read(cx).text().trim().to_owned();
                let n = this.issues_mut(&r).and_then(|i| i.selected);
                if let Some(n) = n.filter(|_| !text.is_empty()) {
                    this.issue_op(&r, issues::Op::Comment(n, text), cx);
                }
            }
            cx.notify();
        });
        Self { list: None, list_running: false, loaded_at: None, filter: Filter::Open, search, selected: None, detail: None, draft: None, comment, op_running: false, notice: None, _subs: [s1, s2] }
    }

    /// The issue shown ("#12"), or "+" for a new one being written.
    pub(super) fn picked(&self) -> Option<String> {
        self.selected.map(|n| format!("#{n}")).or_else(|| self.draft.is_some().then(|| "+".to_owned()))
    }

    pub(super) fn unpick(&mut self) {
        self.selected = None;
        self.draft = None;
    }
}

impl Pulls {
    pub(super) fn new(root: &Path, t: &'static Strings, cx: &mut Context<Shell>) -> Self {
        let search = cx.new(|cx| Field::new(t.pulls_search, cx));
        let comment = comment_area(t, cx);
        let s1 = cx.subscribe(&search, |_, _, _: &FieldEvent, cx| cx.notify());
        let r = root.to_path_buf();
        let s2 = cx.subscribe(&comment, move |this, area, ev: &AreaEvent, cx| {
            if let AreaEvent::Submit = ev {
                let text = area.read(cx).text().trim().to_owned();
                let n = this.pulls_mut(&r).and_then(|p| p.selected);
                if let Some(n) = n.filter(|_| !text.is_empty()) {
                    this.pull_op(&r, pulls::Op::Comment(n, text), cx);
                }
            }
            cx.notify();
        });
        Self {
            list: None,
            list_running: false,
            loaded_at: None,
            filter: Filter::Open,
            search,
            selected: None,
            detail: None,
            files: None,
            files_running: false,
            file: None,
            comment,
            merge_open: false,
            confirm: None,
            checks_open: None,
            op_running: false,
            notice: None,
            _subs: [s1, s2],
        }
    }

    /// The file compared, if one is: the commits it is compared between, and the file.
    pub(super) fn shown_file(&self) -> Option<(String, String, FileChange)> {
        let path = self.file.as_ref()?;
        let (_, Ok(f)) = self.files.as_ref().filter(|(n, _)| Some(*n) == self.selected)? else { return None };
        let change = f.files.iter().find(|c| &c.path == path)?;
        Some((f.head.clone(), f.base.clone(), change.clone()))
    }

    /// The pull request shown ("#12"), or its file's name.
    pub(super) fn picked(&self) -> Option<String> {
        let n = self.selected?;
        Some(match &self.file {
            Some(p) => p.rsplit('/').next().unwrap_or(p).to_owned(),
            None => format!("#{n}"),
        })
    }

    pub(super) fn unpick(&mut self) {
        self.selected = None;
        self.file = None;
    }

    pub(super) fn number(&self) -> Option<u64> {
        self.selected
    }
}

impl Shell {
    fn issues_mut(&mut self, root: &Path) -> Option<&mut Issues> {
        self.repo_mut(root)?.issues.as_mut()
    }

    fn pulls_mut(&mut self, root: &Path) -> Option<&mut Pulls> {
        self.repo_mut(root)?.pulls.as_mut()
    }

    /// Asks `gh` or `glab` on a thread; what it gives comes back to the repository's views.
    fn forge_job(&mut self, root: &Path, job: impl FnOnce(&Path, &'static Strings) -> Msg + Send + 'static, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let root = root.to_path_buf();
        cx.spawn(async move |this, cx| {
            let r = root.clone();
            let msg = cx.background_executor().spawn(async move { job(&r, t) }).await;
            let _ = this.update(cx, |this, cx| {
                this.forge_apply(&root, msg, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn forge_apply(&mut self, root: &Path, msg: Msg, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        match msg {
            Msg::IssueList(result) => {
                if let Some(i) = self.issues_mut(root) {
                    i.list_running = false;
                    i.list = Some(result);
                }
            }
            Msg::IssueDetail(n, result) => {
                if let Some(i) = self.issues_mut(root).filter(|i| i.selected == Some(n)) {
                    i.detail = Some((n, result));
                }
            }
            Msg::IssueOp(op, result) => {
                let Some(i) = self.issues_mut(root) else { return };
                i.op_running = false;
                match result {
                    Ok(n) => {
                        let text = match &op {
                            issues::Op::Create { .. } => t.issues_created,
                            issues::Op::Comment(..) => t.issues_commented,
                            issues::Op::Close(_) => t.issues_closed_done,
                            issues::Op::Reopen(_) => t.issues_reopened,
                        };
                        i.notice = Some((text.replace("{n}", &n.to_string()), false, Instant::now()));
                        if matches!(op, issues::Op::Comment(..)) {
                            i.comment.update(cx, |a, cx| a.set_text("", cx));
                        }
                        // The new one shown, in the list it belongs to.
                        if matches!(op, issues::Op::Create { .. } | issues::Op::Reopen(_)) && i.filter == Filter::Closed {
                            i.filter = Filter::Open;
                        }
                        i.list_running = false;
                        self.issue_select(root, n, cx);
                        self.load_issues(root, cx);
                    }
                    // What was typed stays, to try again.
                    Err(e) => i.notice = Some((e, true, Instant::now())),
                }
                self.fade_forge_notice(cx);
            }
            Msg::PullList(result) => {
                if let Some(p) = self.pulls_mut(root) {
                    p.list_running = false;
                    p.list = Some(result);
                }
            }
            Msg::PullDetail(n, result) => {
                let Some(p) = self.pulls_mut(root).filter(|p| p.selected == Some(n)) else { return };
                let result = result.map(|d| *d);
                // Its files, read again when its branch moved.
                let stale = result.as_ref().ok().filter(|d| p.files.as_ref().is_none_or(|(m, f)| *m != n || f.as_ref().is_ok_and(|f| !d.head_oid.is_empty() && f.head != d.head_oid))).cloned();
                p.detail = Some((n, result));
                if let Some(d) = stale
                    && !p.files_running
                {
                    p.files_running = true;
                    self.forge_job(root, move |root, _| Msg::PullFiles(n, pulls::read_files(root, &d)), cx);
                }
            }
            Msg::PullFiles(n, result) => {
                let Some(p) = self.pulls_mut(root) else { return };
                p.files_running = false;
                if p.selected == Some(n) {
                    // A file gone from it: the conversation again.
                    if result.as_ref().is_ok_and(|f| p.file.as_ref().is_some_and(|path| !f.files.iter().any(|c| &c.path == path))) {
                        p.file = None;
                    }
                    p.files = Some((n, result));
                }
            }
            Msg::PullOp(op, result) => {
                let Some(p) = self.pulls_mut(root) else { return };
                p.op_running = false;
                let n = op.number();
                match result {
                    Ok(()) => {
                        let text = match &op {
                            pulls::Op::Comment(..) => t.pulls_commented,
                            pulls::Op::Approve(_) => t.pulls_approved_done,
                            pulls::Op::Merge(..) => t.pulls_merged_done,
                            pulls::Op::Close(_) => t.pulls_closed_done,
                            pulls::Op::Reopen(_) => t.pulls_reopened,
                            pulls::Op::Checkout(_) => t.pulls_checked_out,
                        };
                        p.notice = Some((text.replace("{n}", &n.to_string()), false, Instant::now()));
                        if matches!(op, pulls::Op::Comment(..)) {
                            p.comment.update(cx, |a, cx| a.set_text("", cx));
                        }
                        let again = p.selected == Some(n);
                        p.list_running = false;
                        // A branch checked out or merged: what the folder holds now.
                        if matches!(op, pulls::Op::Checkout(_) | pulls::Op::Merge(..)) {
                            self.repo_moved(root, cx);
                        }
                        if again {
                            self.pull_select(root, n, cx);
                        }
                        self.load_pulls(root, cx);
                    }
                    Err(e) => p.notice = Some((e, true, Instant::now())),
                }
                self.fade_forge_notice(cx);
            }
        }
    }

    /// A notice that went well goes after a while.
    fn fade_forge_notice(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(5100)).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// Made when its tab first shows; the list read now and then.
    pub(super) fn forge_tick(&mut self, root: &Path, issues_mode: bool, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(repo) = self.repo_mut(root) else { return };
        if issues_mode && repo.issues.is_none() {
            let i = Issues::new(root, t, cx);
            if let Some(repo) = self.repo_mut(root) {
                repo.issues = Some(i);
            }
        } else if !issues_mode && repo.pulls.is_none() {
            let p = Pulls::new(root, t, cx);
            if let Some(repo) = self.repo_mut(root) {
                repo.pulls = Some(p);
            }
        }
        let Some(repo) = self.repo_mut(root) else { return };
        let due = |at: Option<Instant>| at.is_none_or(|at| at.elapsed() >= REFRESH);
        let (issues_due, pulls_due) = (repo.issues.as_ref().is_some_and(|i| due(i.loaded_at)), repo.pulls.as_ref().is_some_and(|p| due(p.loaded_at)));
        if issues_mode && issues_due {
            self.load_issues(root, cx);
        }
        if !issues_mode && pulls_due {
            self.load_pulls(root, cx);
        }
    }

    fn load_issues(&mut self, root: &Path, cx: &mut Context<Self>) {
        let Some(i) = self.issues_mut(root).filter(|i| !i.list_running) else { return };
        i.list_running = true;
        i.loaded_at = Some(Instant::now());
        self.forge_job(root, |root, t| Msg::IssueList(issues::read_list(root, t)), cx);
    }

    fn load_pulls(&mut self, root: &Path, cx: &mut Context<Self>) {
        let Some(p) = self.pulls_mut(root).filter(|p| !p.list_running) else { return };
        p.list_running = true;
        p.loaded_at = Some(Instant::now());
        self.forge_job(root, |root, t| Msg::PullList(pulls::read_list(root, t)), cx);
    }

    /// Test instances: the first issue of the list opened.
    pub(super) fn debug_pick_issue(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.issues_mut(root).and_then(|i| i.list.as_ref()?.as_ref().ok()?.first().map(|x| x.number));
        if let Some(n) = first {
            self.issue_select(root, n, cx);
            self.show_forge(window, cx);
        }
    }

    /// The text of a comment, to select and copy; kept while it is shown.
    pub(super) fn select_text(&self, text: &str, cx: &mut Context<Self>) -> AnyElement {
        let mut map = self.select_texts.borrow_mut();
        if map.len() > 400 {
            map.clear();
        }
        map.entry(text.to_owned()).or_insert_with(|| cx.new(|cx| SelectText::new(text.to_owned(), cx))).clone().into_any_element()
    }

    fn issue_select(&mut self, root: &Path, n: u64, cx: &mut Context<Self>) {
        self.select_texts.borrow_mut().clear();
        let Some(i) = self.issues_mut(root) else { return };
        i.draft = None;
        if i.selected != Some(n) {
            i.selected = Some(n);
            i.detail = None;
            i.comment.update(cx, |a, cx| a.set_text("", cx));
        }
        self.forge_job(root, move |root, t| Msg::IssueDetail(n, issues::read_detail(root, n, t)), cx);
    }

    fn pull_select(&mut self, root: &Path, n: u64, cx: &mut Context<Self>) {
        self.select_texts.borrow_mut().clear();
        let Some(p) = self.pulls_mut(root) else { return };
        if p.selected != Some(n) {
            p.selected = Some(n);
            p.detail = None;
            p.files = None;
            p.file = None;
            p.confirm = None;
            p.merge_open = false;
            p.checks_open = None;
            p.comment.update(cx, |a, cx| a.set_text("", cx));
        }
        self.forge_job(root, move |root, t| Msg::PullDetail(n, pulls::read_detail(root, n, t).map(Box::new)), cx);
    }

    fn issue_op(&mut self, root: &Path, op: issues::Op, cx: &mut Context<Self>) {
        let Some(i) = self.issues_mut(root).filter(|i| !i.op_running) else { return };
        i.op_running = true;
        i.notice = None;
        self.forge_job(
            root,
            move |root, t| {
                let result = issues::run_op(root, &op, t);
                Msg::IssueOp(op, result)
            },
            cx,
        );
    }

    fn pull_op(&mut self, root: &Path, op: pulls::Op, cx: &mut Context<Self>) {
        let Some(p) = self.pulls_mut(root).filter(|p| !p.op_running) else { return };
        p.op_running = true;
        p.notice = None;
        p.confirm = None;
        p.merge_open = false;
        self.forge_job(
            root,
            move |root, t| {
                let result = pulls::run_op(root, &op, t);
                Msg::PullOp(op, result)
            },
            cx,
        );
    }

    // In the island.

    /// The issues: open, closed or all, searchable; a new one.
    pub(super) fn issues_side(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.forge_tick(root, true, cx);
        let t = self.config.settings.language.strings();
        let look = cx.global::<Look>().clone();
        let g = &look.glass;
        let Some(i) = self.repo_ref(root).and_then(|r| r.issues.as_ref()) else { return div().into_any_element() };
        let filters = [(Filter::Open, t.issues_open), (Filter::Closed, t.issues_closed), (Filter::All, t.issues_all)];
        let (r1, r2, r3) = (root.to_path_buf(), root.to_path_buf(), root.to_path_buf());
        let tools = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(div().flex_1().min_w_0().px(px(8.)).py(px(4.)).rounded(px(10.)).bg(g.hover).border_1().border_color(g.edge).text_size(px(12.5)).child(i.search.clone()))
            .when(i.list_running, |d| d.child(div().text_size(px(11.)).text_color(g.muted).child("…")))
            .child(small(g, "issues-refresh", "refresh").tooltip(tooltip(t.git_refresh)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(i) = this.issues_mut(&r1) {
                    i.list_running = false;
                }
                this.load_issues(&r1, cx);
                cx.notify();
            })))
            .child(small(g, "issues-new", "plus").tooltip(tooltip(t.issues_new)).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.new_issue(&r2, window, cx))));
        let filter = i.filter;
        let seg = segmented(g, "issues-filter", &filters.map(|(f, l)| (l, f == filter)), cx.listener(move |this, k: &usize, _, cx| {
            if let Some(i) = this.issues_mut(&r3) {
                i.filter = filters[*k].0;
            }
            cx.notify();
        }));
        let body: AnyElement = match &i.list {
            None => muted(g, t.issues_loading),
            Some(Err(e)) => div().px(px(6.)).text_size(px(12.)).text_color(danger()).child(e.clone()).into_any_element(),
            Some(Ok(list)) => {
                let needle = i.search.read(cx).text().trim().to_lowercase();
                let number = needle.trim_start_matches('#').parse::<u64>().ok();
                let shown: Vec<&issues::Issue> = list
                    .iter()
                    .filter(|x| match i.filter {
                        Filter::Open => is_open(&x.state),
                        Filter::Closed => !is_open(&x.state),
                        Filter::Merged | Filter::All => true,
                    })
                    .filter(|x| needle.is_empty() || Some(x.number) == number || x.title.to_lowercase().contains(&needle) || x.labels.iter().any(|l| l.name.to_lowercase().contains(&needle)) || login(&x.author).to_lowercase().contains(&needle))
                    .collect();
                if shown.is_empty() {
                    muted(g, t.issues_empty)
                } else {
                    div()
                        .id("issues-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .children(shown.into_iter().map(|x| {
                            let (root, n) = (root.to_path_buf(), x.number);
                            issue_row(x, i.selected == Some(n), &look, t).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.issue_select(&root, n, cx);
                                this.show_forge(window, cx);
                            }))
                        }))
                        .into_any_element()
                }
            }
        };
        let _ = window;
        div().flex().flex_col().gap(px(6.)).flex_1().min_h_0().child(seg).child(tools).child(body).into_any_element()
    }

    fn new_issue(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let title = cx.new(|cx| Field::new(t.issues_title_hint, cx));
        let body = cx.new(|cx| {
            let mut a = TextArea::new(t.issues_body_hint, cx);
            a.auto_height = Some((8, 24));
            a
        });
        let s1 = cx.subscribe(&title, |_, _, _: &FieldEvent, cx| cx.notify());
        let s2 = cx.subscribe(&body, |_, _, _: &AreaEvent, cx| cx.notify());
        window.focus(&title.read(cx).focus.clone());
        if let Some(i) = self.issues_mut(root) {
            i.selected = None;
            i.draft = Some(Draft { title, body, _subs: [s1, s2] });
        }
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.show_diff = true;
            tab.doc = None;
        }
        cx.notify();
    }

    /// The pull requests: open, merged, closed or all, searchable; one open: its files.
    pub(super) fn pulls_side(&mut self, root: &Path, cx: &mut Context<Self>) -> AnyElement {
        self.forge_tick(root, false, cx);
        let t = self.config.settings.language.strings();
        let look = cx.global::<Look>().clone();
        let g = &look.glass;
        let Some(p) = self.repo_ref(root).and_then(|r| r.pulls.as_ref()) else { return div().into_any_element() };
        if p.selected.is_some() {
            return self.pull_files_side(root, p, &look, cx);
        }
        let filters = [(Filter::Open, t.issues_open), (Filter::Merged, t.pulls_merged), (Filter::Closed, t.issues_closed), (Filter::All, t.issues_all)];
        let (r1, r3) = (root.to_path_buf(), root.to_path_buf());
        let tools = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(div().flex_1().min_w_0().px(px(8.)).py(px(4.)).rounded(px(10.)).bg(g.hover).border_1().border_color(g.edge).text_size(px(12.5)).child(p.search.clone()))
            .when(p.list_running, |d| d.child(div().text_size(px(11.)).text_color(g.muted).child("…")))
            .child(small(g, "pulls-refresh", "refresh").tooltip(tooltip(t.git_refresh)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(p) = this.pulls_mut(&r1) {
                    p.list_running = false;
                }
                this.load_pulls(&r1, cx);
                cx.notify();
            })));
        let filter = p.filter;
        let seg = segmented(g, "pulls-filter", &filters.map(|(f, l)| (l, f == filter)), cx.listener(move |this, k: &usize, _, cx| {
            if let Some(p) = this.pulls_mut(&r3) {
                p.filter = filters[*k].0;
            }
            cx.notify();
        }));
        let body: AnyElement = match &p.list {
            None => muted(g, t.pulls_loading),
            Some(Err(e)) => div().px(px(6.)).text_size(px(12.)).text_color(danger()).child(e.clone()).into_any_element(),
            Some(Ok(list)) => {
                let needle = p.search.read(cx).text().trim().to_lowercase();
                let number = needle.trim_start_matches(['#', '!']).parse::<u64>().ok();
                let shown: Vec<&pulls::Pull> = list
                    .iter()
                    .filter(|x| match p.filter {
                        Filter::Open => x.state.open(),
                        Filter::Merged => x.state == State::Merged,
                        Filter::Closed => x.state == State::Closed,
                        Filter::All => true,
                    })
                    .filter(|x| {
                        needle.is_empty()
                            || Some(x.number) == number
                            || x.title.to_lowercase().contains(&needle)
                            || x.head.to_lowercase().contains(&needle)
                            || x.labels.iter().any(|l| l.name.to_lowercase().contains(&needle))
                            || login(&x.author).to_lowercase().contains(&needle)
                    })
                    .collect();
                if shown.is_empty() {
                    muted(g, t.pulls_empty)
                } else {
                    div()
                        .id("pulls-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .children(shown.into_iter().map(|x| {
                            let (root, n) = (root.to_path_buf(), x.number);
                            pull_row(x, &look, t).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.pull_select(&root, n, cx);
                                this.show_forge(window, cx);
                            }))
                        }))
                        .into_any_element()
                }
            }
        };
        div().flex().flex_col().gap(px(6.)).flex_1().min_h_0().child(seg).child(tools).child(body).into_any_element()
    }

    /// The pull request open: back to the list, its title and branches, its conversation and its files.
    fn pull_files_side(&self, root: &Path, p: &Pulls, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let g = &look.glass;
        let Some(number) = p.selected else { return div().into_any_element() };
        let listed = p.list.as_ref().and_then(|l| l.as_ref().ok()).and_then(|l| l.iter().find(|x| x.number == number)).cloned();
        let detail = p.detail.as_ref().and_then(|(_, d)| d.as_ref().ok());
        let title = detail.map(|d| d.title.clone()).or_else(|| listed.as_ref().map(|x| x.title.clone())).unwrap_or_default();
        let state = detail.map(|d| d.state).or(listed.as_ref().map(|x| x.state));
        let branches = detail.map(|d| (d.head.clone(), d.base.clone())).or_else(|| listed.as_ref().map(|x| (x.head.clone(), x.base.clone())));
        let (r1, r2) = (root.to_path_buf(), root.to_path_buf());
        let mut list = div()
            .id("pull-files")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(4.))
            .child(back_link("pull-back", t.pulls_back, g).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                if let Some(p) = this.pulls_mut(&r1) {
                    p.unpick();
                }
                if let Some(tab) = this.tabs.get_mut(this.active) {
                    tab.show_diff = false;
                }
                this.focus_pane(window, cx);
                cx.notify();
            })))
            .child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).child(title))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .text_size(px(11.5))
                    .children(state.map(|s| div().font_weight(FontWeight::BOLD).text_color(hsla(s.color(&look.theme))).child(s.label(t))))
                    .child(div().text_color(g.muted).child(format!("#{number}"))),
            )
            .children(branches.map(|(head, base)| {
                div().id("pull-branches").whitespace_nowrap().overflow_hidden().text_ellipsis().font_family(crate::ui::pane::mono_font()).text_size(px(11.5)).text_color(g.accent).tooltip(tooltip(format!("{head} → {base}"))).child(format!("{head}  →  {base}"))
            }))
            .child(div().h(px(1.)).my(px(4.)).bg(g.edge));
        // The conversation, as a row above the files.
        let on = p.file.is_none();
        list = list.child(
            div()
                .id("pull-conversation")
                .h(px(26.))
                .flex()
                .items_center()
                .gap(px(7.))
                .px(px(6.))
                .rounded(px(8.))
                .cursor_pointer()
                .when(on, |d| d.bg(g.picked))
                .when(!on, |d| d.hover(|s| s.bg(g.hover)))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    if let Some(p) = this.pulls_mut(&r2) {
                        p.file = None;
                    }
                    this.show_forge(window, cx);
                }))
                .child(icon("file-text", 14., g.accent))
                .child(div().text_size(px(13.)).child(t.pulls_conversation)),
        );
        list = match p.files.as_ref().filter(|(n, _)| *n == number) {
            None => list.child(div().text_size(px(12.)).text_color(g.muted).child(t.pulls_files_loading)),
            Some((_, Err(e))) => list.child(div().text_size(px(12.)).text_color(danger()).child(e.clone())),
            Some((_, Ok(f))) => list.child(div().text_size(px(11.5)).text_color(g.muted).child(t.git_commit_files.replace("{n}", &f.files.len().to_string()))).children(f.files.iter().enumerate().map(|(k, change)| {
                let (root, path) = (root.to_path_buf(), change.path.clone());
                super::gitview::file_row(("pull-file", k), change, p.file.as_ref() == Some(&change.path), look, t).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    let Some(p) = this.pulls_mut(&root) else { return };
                    if p.file.as_ref() != Some(&path) {
                        p.file = Some(path.clone());
                        this.pull_file_picked(&root, cx);
                    }
                    this.show_forge(window, cx);
                }))
            })),
        };
        list.into_any_element()
    }

    /// What was picked shows in place of the terminals.
    fn show_forge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.show_diff = true;
            tab.doc = None;
        }
        window.focus(&self.focus);
        cx.notify();
    }

    // In place of the terminals.

    /// The issue picked, or the new one.
    pub(super) fn issue_view(&self, root: &Path, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let look = cx.global::<Look>().clone();
        let g = &look.glass;
        let Some(i) = self.repo_ref(root).and_then(|r| r.issues.as_ref()) else { return div().into_any_element() };
        let notice = self.notice_el(root, i.notice.clone(), true, &look, cx);
        if let Some(draft) = &i.draft {
            let (r1, r2) = (root.to_path_buf(), root.to_path_buf());
            let ready = !draft.title.read(cx).text().trim().is_empty() && !i.op_running;
            return page(g)
                .children(notice)
                .child(div().text_size(px(19.)).font_weight(FontWeight::BOLD).child(t.issues_new))
                .child(input_box(g).text_size(px(14.)).child(draft.title.clone()))
                .child(input_box(g).text_size(px(13.)).child(draft.body.clone()))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .when(i.op_running, |d| d.child(div().text_color(g.muted).child("…")))
                        .child(button(g, "issue-cancel", t.cancel, false, true).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(i) = this.issues_mut(&r1) {
                                i.draft = None;
                            }
                            cx.notify();
                        })))
                        .child(button(g, "issue-create", t.issues_create, true, ready).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let Some(i) = this.issues_mut(&r2) else { return };
                            let Some(d) = &i.draft else { return };
                            let (title, body) = (d.title.read(cx).text().trim().to_owned(), d.body.read(cx).text().trim().to_owned());
                            if !title.is_empty() {
                                this.issue_op(&r2, issues::Op::Create { title, body }, cx);
                            }
                        }))),
                )
                .into_any_element();
        }
        let Some(number) = i.selected else { return centered(g, t.issues_pick) };
        let d = match i.detail.as_ref().filter(|(n, _)| *n == number) {
            None => return centered(g, &t.issues_loading_one.replace("{n}", &number.to_string())),
            Some((_, Err(e))) => return page(g).children(notice).child(div().text_size(px(13.)).text_color(danger()).child(e.clone())).into_any_element(),
            Some((_, Ok(d))) => d,
        };
        let theme = &look.theme;
        let open = is_open(&d.state);
        let (label, color) = if open { (t.issues_state_open, hsla(theme.ansi[2])) } else { (t.issues_state_closed, hsla(theme.ansi[5])) };
        let url = d.url.clone();
        let web = if d.url.contains("github.com") { t.issues_open_web } else { t.issues_open_gitlab };
        let (text, action) = if open { (t.issues_close, issues::Op::Close(number)) } else { (t.issues_reopen, issues::Op::Reopen(number)) };
        let r1 = root.to_path_buf();
        let head = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .flex_none()
            .children(notice)
            .child(div().text_size(px(19.)).font_weight(FontWeight::BOLD).child(d.title.clone()))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(state_chip(label, color))
                    .child(div().text_size(px(12.)).text_color(g.muted).child(format!("#{}  ·  {}  ·  {}", d.number, login(&d.author), ago(timestamp(&d.created_at), t))))
                    .children(d.labels.iter().map(|l| label_chip(l, &look))),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(button(g, "issue-web", web, false, url.starts_with("https://")).on_click(move |_, _, _| {
                        if url.starts_with("https://") {
                            crate::terminal::open_url(&url);
                        }
                    }))
                    .child(button(g, "issue-close", text, false, !i.op_running).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.issue_op(&r1, action.clone(), cx))))
                    .when(i.op_running, |d| d.child(div().text_color(g.muted).child("…"))),
            )
            .child(div().h(px(1.)).bg(g.edge));
        // The description and the comments, then a comment to add at the bottom.
        let body = d.body.trim();
        let mut posts = div().id("issue-posts").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(8.)).child(post(&look, login(&d.author), &d.created_at, (!body.is_empty()).then(|| self.select_text(body, cx)), t));
        if !d.comments.is_empty() {
            posts = posts.child(div().text_size(px(12.)).text_color(g.muted).child(t.issues_comments.replace("{n}", &d.comments.len().to_string())));
        }
        for c in &d.comments {
            posts = posts.child(post(&look, login(&c.author), &c.created_at, Some(self.select_text(c.body.trim(), cx)), t));
        }
        let composer = self.composer(root, i.comment.clone(), i.op_running, true, &look, cx);
        page(g).child(head).child(posts).child(composer).into_any_element()
    }

    /// The pull request picked: its conversation, its checks, what can be done with it.
    pub(super) fn pull_view(&self, root: &Path, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let look = cx.global::<Look>().clone();
        let g = &look.glass;
        let theme = &look.theme;
        let Some(p) = self.repo_ref(root).and_then(|r| r.pulls.as_ref()) else { return div().into_any_element() };
        let notice = self.notice_el(root, p.notice.clone(), false, &look, cx);
        let Some(number) = p.selected else { return centered(g, t.pulls_pick) };
        let d = match p.detail.as_ref().filter(|(n, _)| *n == number) {
            None => return centered(g, &t.pulls_loading_one.replace("{n}", &number.to_string())),
            Some((_, Err(e))) => return page(g).children(notice).child(div().text_size(px(13.)).text_color(danger()).child(e.clone())).into_any_element(),
            Some((_, Ok(d))) => d,
        };
        let gitlab = d.url.contains("/-/merge_requests/");
        let color = hsla(d.state.color(theme));
        let decision = match d.decision.as_str() {
            "APPROVED" => Some((t.pulls_approved, hsla(theme.ansi[2]))),
            "CHANGES_REQUESTED" => Some((t.pulls_changes_requested, hsla(theme.ansi[1]))),
            "REVIEW_REQUIRED" if d.state.open() => Some((t.pulls_review_required, hsla(theme.ansi[3]))),
            _ => None,
        };
        let mono = |text: String, c: Hsla| div().font_family(crate::ui::pane::mono_font()).text_size(px(12.)).text_color(c).child(text);
        let idle = !p.op_running;
        let url = d.url.clone();
        let web = if gitlab { t.issues_open_gitlab } else { t.issues_open_web };
        let (r1, r2, r3, r4) = (root.to_path_buf(), root.to_path_buf(), root.to_path_buf(), root.to_path_buf());
        let (close_text, close_op) = if d.state.open() { (t.pulls_close, pulls::Op::Close(number)) } else { (t.pulls_reopen, pulls::Op::Reopen(number)) };
        let mut actions = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(button(g, "pull-web", web, false, url.starts_with("https://")).on_click(move |_, _, _| {
                if url.starts_with("https://") {
                    crate::terminal::open_url(&url);
                }
            }))
            .child(button(g, "pull-checkout", t.pulls_checkout, false, idle).tooltip(tooltip(t.pulls_checkout_hint.replace("{branch}", &d.head))).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pull_op(&r1, pulls::Op::Checkout(number), cx))));
        if d.state.open() {
            actions = actions
                .child(button(g, "pull-approve", t.pulls_approve, false, idle).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pull_op(&r2, pulls::Op::Approve(number), cx))))
                .child(button(g, "pull-merge", t.pulls_merge, false, idle && d.state == State::Open).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(p) = this.pulls_mut(&r3) {
                        p.merge_open = !p.merge_open;
                    }
                    cx.notify();
                })));
        }
        if d.state != State::Merged {
            actions = actions.child(button(g, "pull-close", close_text, false, idle).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pull_op(&r4, close_op.clone(), cx))));
        }
        actions = actions.when(p.op_running, |a| a.child(div().text_color(g.muted).child("…")));
        // The ways to merge, then the one picked to confirm.
        let methods: &[(Method, &'static str)] = if gitlab {
            &[(Method::Squash, t.pulls_merge_squash), (Method::Merge, t.pulls_merge_commit)]
        } else {
            &[(Method::Squash, t.pulls_merge_squash), (Method::Merge, t.pulls_merge_commit), (Method::Rebase, t.pulls_merge_rebase)]
        };
        let merge_menu = (p.merge_open && d.state == State::Open).then(|| {
            div().flex().flex_wrap().gap(px(6.)).children(methods.iter().enumerate().map(|(k, (method, label))| {
                let (root, method) = (root.to_path_buf(), *method);
                button(g, ("pull-method", k), label, false, true).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(p) = this.pulls_mut(&root) {
                        p.confirm = Some(method);
                        p.merge_open = false;
                    }
                    cx.notify();
                }))
            }))
        });
        let confirm = p.confirm.map(|method| {
            let how = match method {
                Method::Squash => t.pulls_merge_squash,
                Method::Merge => t.pulls_merge_commit,
                Method::Rebase => t.pulls_merge_rebase,
            };
            let (r1, r2) = (root.to_path_buf(), root.to_path_buf());
            let c = hsla(theme.ansi[5]);
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(10.))
                .bg(with_alpha_hsla(c, 0.12))
                .child(div().flex_1().text_size(px(12.5)).child(t.pulls_merge_confirm.replace("{n}", &number.to_string()).replace("{base}", &d.base).replace("{how}", how)))
                .child(button(g, "pull-merge-go", t.pulls_merge, true, idle).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pull_op(&r1, pulls::Op::Merge(number, method), cx))))
                .child(button(g, "pull-merge-cancel", t.cancel, false, true).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(p) = this.pulls_mut(&r2) {
                        p.confirm = None;
                    }
                    cx.notify();
                })))
        });
        // The checks of its last commit.
        let checks = (!d.checks.is_empty()).then(|| {
            let failed = d.checks.iter().filter(|c| c.state == Check::Failed).count();
            let pending = d.checks.iter().filter(|c| c.state == Check::Pending).count();
            let (summary, c) = if failed > 0 {
                (t.pulls_checks_failed.replace("{n}", &failed.to_string()), hsla(theme.ansi[1]))
            } else if pending > 0 {
                (t.pulls_checks_pending.replace("{n}", &pending.to_string()), hsla(theme.ansi[3]))
            } else {
                (t.pulls_checks_passed.to_owned(), hsla(theme.ansi[2]))
            };
            let open = p.checks_open.unwrap_or(failed > 0);
            let root = root.to_path_buf();
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .id("pull-checks")
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .text_color(c)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(p) = this.pulls_mut(&root) {
                                p.checks_open = Some(!open);
                            }
                            cx.notify();
                        }))
                        .child(icon(if open { "chevron-down" } else { "chevron-right" }, 12., c))
                        .child(summary),
                )
                .when(open, |d2| {
                    d2.children(d.checks.iter().enumerate().map(|(k, check)| {
                        let (mark, color) = match check.state {
                            Check::Passed => ("✓", hsla(theme.ansi[2])),
                            Check::Failed => ("✕", hsla(theme.ansi[1])),
                            Check::Pending => ("●", hsla(theme.ansi[3])),
                            Check::Skipped => ("–", g.muted),
                        };
                        let url = check.url.clone();
                        let link = url.starts_with("https://");
                        div()
                            .id(("pull-check", k))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .pl(px(18.))
                            .text_size(px(12.5))
                            .when(link, |d| d.cursor_pointer().hover(|s| s.text_color(g.accent)).tooltip(tooltip(url.clone())))
                            .on_click(move |_, _, _| {
                                if url.starts_with("https://") {
                                    crate::terminal::open_url(&url);
                                }
                            })
                            .child(div().text_color(color).child(mark))
                            .child(check.name.clone())
                    }))
                })
        });
        let head = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .flex_none()
            .children(notice)
            .child(div().text_size(px(19.)).font_weight(FontWeight::BOLD).child(d.title.clone()))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(state_chip(d.state.label(t), color))
                    .child(div().text_size(px(12.)).text_color(g.muted).child(format!("#{}  ·  {}  ·  {}", d.number, login(&d.author), ago(timestamp(&d.created_at), t))))
                    .children(decision.map(|(text, c)| div().text_size(px(12.)).text_color(c).child(format!("·  {text}"))))
                    .children(d.labels.iter().map(|l| label_chip(l, &look))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(mono(format!("{}  →  {}", d.head, d.base), g.accent))
                    .when(d.added + d.removed > 0, |x| x.child(mono(format!("+{}", d.added), hsla(theme.ansi[2]))).child(mono(format!("−{}", d.removed), hsla(theme.ansi[1]))))
                    .when(d.conflicts && d.state.open(), |x| x.child(div().text_size(px(12.)).text_color(hsla(theme.ansi[3])).child(format!("⚠  {}", t.pulls_conflicts.replace("{base}", &d.base))))),
            )
            .child(actions)
            .children(merge_menu)
            .children(confirm)
            .children(checks)
            .child(div().h(px(1.)).bg(g.edge));
        // The description, the comments and reviews, then a comment to add at the bottom.
        let body = d.body.trim();
        let mut posts = div().id("pull-posts").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(8.)).child(post(&look, login(&d.author), &d.created_at, (!body.is_empty()).then(|| self.select_text(body, cx)), t));
        for e in &d.entries {
            let who = match e.review.as_deref() {
                Some("APPROVED") => format!("{}  ·  ✓ {}", e.author, t.pulls_review_approved),
                Some("CHANGES_REQUESTED") => format!("{}  ·  ✕ {}", e.author, t.pulls_review_changes),
                Some("DISMISSED") => format!("{}  ·  {}", e.author, t.pulls_review_dismissed),
                _ => e.author.clone(),
            };
            let body = e.body.trim();
            posts = if body.is_empty() {
                // An approval without a word: one line.
                posts.child(div().text_size(px(12.)).text_color(g.muted).child(format!("{who}  ·  {}", ago(timestamp(&e.at), t))))
            } else {
                posts.child(post(&look, &who, &e.at, Some(self.select_text(body, cx)), t))
            };
        }
        let composer = self.composer(root, p.comment.clone(), p.op_running, false, &look, cx);
        page(g).child(head).child(posts).child(composer).into_any_element()
    }

    /// The comment to add, and its button.
    fn composer(&self, root: &Path, area: Entity<TextArea>, running: bool, issue: bool, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let g = &look.glass;
        let ready = !area.read(cx).text().trim().is_empty() && !running;
        let root = root.to_path_buf();
        let a = area.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .flex_none()
            .child(input_box(g).text_size(px(13.)).child(area))
            .child(div().flex().justify_end().child(button(g, "forge-comment", t.issues_comment, true, ready).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let text = a.read(cx).text().trim().to_owned();
                if text.is_empty() {
                    return;
                }
                if issue {
                    if let Some(n) = this.issues_mut(&root).and_then(|i| i.selected) {
                        this.issue_op(&root, issues::Op::Comment(n, text), cx);
                    }
                } else if let Some(n) = this.pulls_mut(&root).and_then(|p| p.selected) {
                    this.pull_op(&root, pulls::Op::Comment(n, text), cx);
                }
            }))))
            .into_any_element()
    }

    fn notice_el(&self, root: &Path, notice: Option<(String, bool, Instant)>, issue: bool, look: &Look, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (text, failed, at) = notice?;
        if !failed && at.elapsed() > Duration::from_secs(5) {
            return None;
        }
        let color = if failed { hsla(look.theme.ansi[1]) } else { hsla(look.theme.ansi[2]) };
        let root = root.to_path_buf();
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .py(px(7.))
                .rounded(px(10.))
                .bg(with_alpha_hsla(color, 0.12))
                .text_size(px(12.5))
                .text_color(color)
                .child(div().flex_1().child(text))
                .child(small(&look.glass, "forge-notice-close", "x").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if issue {
                        if let Some(i) = this.issues_mut(&root) {
                            i.notice = None;
                        }
                    } else if let Some(p) = this.pulls_mut(&root) {
                        p.notice = None;
                    }
                    cx.notify();
                })))
                .into_any_element(),
        )
    }
}

/// The page in place of the terminals.
fn page(g: &Glass) -> gpui::Div {
    div().size_full().flex().flex_col().gap(px(10.)).px(px(24.)).py(px(18.)).rounded(px(18.)).overflow_hidden().bg(g.pane_focused).border_1().border_color(g.edge)
}

fn centered(g: &Glass, text: &str) -> AnyElement {
    div().size_full().flex().items_center().justify_center().rounded(px(18.)).bg(g.pane_focused).border_1().border_color(g.edge).text_size(px(14.)).text_color(g.muted).child(text.to_owned()).into_any_element()
}

fn muted(g: &Glass, text: &str) -> AnyElement {
    div().px(px(6.)).text_size(px(12.5)).text_color(g.muted).child(text.to_owned()).into_any_element()
}

fn input_box(g: &Glass) -> gpui::Div {
    div().px(px(10.)).py(px(7.)).rounded(px(10.)).bg(g.hover).border_1().border_color(g.edge)
}

fn button(g: &Glass, id: impl Into<gpui::ElementId>, label: &str, main: bool, enabled: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id.into())
        .px(px(14.))
        .py(px(6.))
        .rounded_full()
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .when(main && enabled, |d| d.bg(g.accent).text_color(g.on_accent).cursor_pointer())
        .when(!main && enabled, |d| d.bg(g.hover).cursor_pointer().hover(|s| s.bg(g.picked)))
        .when(!enabled, |d| d.bg(g.hover).text_color(g.muted).opacity(0.6))
        .child(label.to_owned())
}

fn small(g: &Glass, id: &'static str, glyph: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .group(id)
        .flex_none()
        .size(px(24.))
        .rounded(px(7.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(g.hover))
        .child(icon(glyph, 14., g.muted).group_hover(id, |s| s.text_color(g.text)))
}

fn back_link(id: &'static str, label: &str, g: &Glass) -> gpui::Stateful<gpui::Div> {
    div().id(id).py(px(3.)).cursor_pointer().text_size(px(12.5)).text_color(g.muted).hover(|s| s.text_color(g.text)).child(format!("←  {label}"))
}

/// Open / closed / all...: the one clicked (its index) goes to `on`.
pub(super) fn segmented(g: &Glass, id: &'static str, items: &[(&'static str, bool)], on: impl Fn(&usize, &mut Window, &mut gpui::App) + 'static) -> AnyElement {
    let on = std::rc::Rc::new(on);
    div()
        .flex()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(10.))
        .bg(g.hover)
        .children(items.iter().enumerate().map(|(k, (label, picked))| {
            let on = on.clone();
            div()
                .id((id, k))
                .flex_1()
                .min_w_0()
                .py(px(4.))
                .rounded(px(8.))
                .flex()
                .justify_center()
                .cursor_pointer()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .px(px(2.))
                .text_size(px(11.5))
                .when(*picked, |d| d.bg(g.picked).text_color(g.text).font_weight(FontWeight::SEMIBOLD))
                .when(!picked, |d| d.text_color(g.muted).hover(|s| s.text_color(g.text)))
                .on_click(move |_, window, cx| on(&k, window, cx))
                .child(*label)
        }))
        .into_any_element()
}

fn state_chip(label: &str, color: Hsla) -> gpui::Div {
    div().px(px(9.)).py(px(2.)).rounded_full().bg(with_alpha_hsla(color, 0.18)).text_size(px(12.)).font_weight(FontWeight::BOLD).text_color(color).child(label.to_owned())
}

/// A label's color on the forge, kept readable on this theme.
fn label_color(label: &Label, look: &Look) -> Hsla {
    let theme = &look.theme;
    let rgb = u32::from_str_radix(label.color.trim_start_matches('#'), 16).ok().filter(|_| label.color.len() >= 6);
    let Some(rgb) = rgb else { return look.glass.accent };
    let c = ecolor::Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
    // Too dark on a dark theme (or too light on a light one): toward the text color.
    let luma = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    hsla(if (theme.dark && luma < 90.) || (!theme.dark && luma > 190.) { c.lerp_to_gamma(theme.text, 0.5) } else { c })
}

fn label_chip(label: &Label, look: &Look) -> gpui::Div {
    let c = label_color(label, look);
    div().flex_none().px(px(8.)).py(px(1.)).rounded_full().bg(with_alpha_hsla(c, 0.18)).text_size(px(11.5)).text_color(c).whitespace_nowrap().child(label.name.clone())
}

/// The description or a comment: who and when, then the text (Markdown, shown as written).
fn post(look: &Look, author: &str, created_at: &str, body: Option<AnyElement>, t: &Strings) -> gpui::Div {
    let g = &look.glass;
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .flex_none()
        .px(px(14.))
        .py(px(10.))
        .rounded(px(12.))
        .bg(g.hover)
        .border_1()
        .border_color(g.edge)
        .child(div().text_size(px(11.5)).text_color(g.muted).child(format!("{author}  ·  {}", ago(timestamp(created_at), t))))
        .child(match body {
            Some(text) => div().text_size(px(13.)).child(text),
            None => div().text_size(px(12.5)).italic().text_color(g.muted).child(t.issues_no_body),
        })
}

/// An issue in the list: open or closed, its number and title; below, its labels, author and age.
fn issue_row(issue: &issues::Issue, selected: bool, look: &Look, t: &Strings) -> gpui::Stateful<gpui::Div> {
    let g = &look.glass;
    let color = if is_open(&issue.state) { hsla(look.theme.ansi[2]) } else { hsla(look.theme.ansi[5]) };
    div()
        .id(("issue", issue.number as usize))
        .h(px(ROW_H))
        .flex()
        .gap(px(8.))
        .px(px(4.))
        .rounded(px(8.))
        .cursor_pointer()
        .when(selected, |d| d.bg(g.picked))
        .when(!selected, |d| d.hover(|s| s.bg(g.hover)))
        .tooltip(tooltip(issue.title.clone()))
        .child(div().pt(px(9.)).flex_none().child(div().size(px(11.)).rounded_full().border_2().border_color(color).flex().items_center().justify_center().child(div().size(px(3.)).rounded_full().bg(color))))
        .child(
            div()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(3.))
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .min_w_0()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(div().flex_none().font_family(crate::ui::pane::mono_font()).text_size(px(11.5)).text_color(g.muted).child(format!("#{}", issue.number)))
                        .child(div().min_w_0().overflow_hidden().text_ellipsis().text_size(px(13.)).child(issue.title.clone())),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .children(issue.labels.iter().take(2).map(|l| {
                            let c = label_color(l, look);
                            div().flex_none().max_w(px(80.)).px(px(5.)).rounded_full().bg(with_alpha_hsla(c, 0.18)).text_size(px(10.5)).text_color(c).overflow_hidden().text_ellipsis().child(l.name.clone())
                        }))
                        .child(div().min_w_0().overflow_hidden().text_ellipsis().text_size(px(11.5)).text_color(g.muted).child(format!("{}  ·  {}", login(&issue.author), ago(timestamp(&issue.created_at), t)))),
                ),
        )
}

/// A pull request in the list: its state, number and title; below, its branch, author and age.
fn pull_row(pull: &pulls::Pull, look: &Look, t: &Strings) -> gpui::Stateful<gpui::Div> {
    let g = &look.glass;
    let color = hsla(pull.state.color(&look.theme));
    // Two commits joined: the branch, filled once merged.
    let merged = pull.state == State::Merged;
    let mark = div()
        .flex_none()
        .pt(px(7.))
        .w(px(12.))
        .flex()
        .flex_col()
        .items_center()
        .child(div().size(px(5.)).rounded_full().bg(color))
        .child(div().w(px(1.5)).h(px(6.)).bg(color))
        .child(div().size(px(5.)).rounded_full().when(merged, |d| d.bg(color)).when(!merged, |d| d.border_1().border_color(color)));
    div()
        .id(("pull", pull.number as usize))
        .h(px(ROW_H))
        .flex()
        .gap(px(8.))
        .px(px(4.))
        .rounded(px(8.))
        .cursor_pointer()
        .hover(|s| s.bg(g.hover))
        .tooltip(tooltip(format!("{}\n{} → {}", pull.title, pull.head, pull.base)))
        .child(mark)
        .child(
            div()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(3.))
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .min_w_0()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(div().flex_none().font_family(crate::ui::pane::mono_font()).text_size(px(11.5)).text_color(g.muted).child(format!("#{}", pull.number)))
                        .when(pull.state == State::Draft, |d| d.child(div().flex_none().text_size(px(11.5)).text_color(g.muted).child(t.pulls_state_draft)))
                        .child(div().min_w_0().overflow_hidden().text_ellipsis().text_size(px(13.)).child(pull.title.clone())),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .min_w_0()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_size(px(11.5))
                        .child(div().flex_none().max_w(px(110.)).overflow_hidden().text_ellipsis().font_family(crate::ui::pane::mono_font()).text_size(px(11.)).text_color(with_alpha_hsla(g.accent, 0.85)).child(pull.head.clone()))
                        .child(div().min_w_0().overflow_hidden().text_ellipsis().text_color(g.muted).child(format!("·  {}  ·  {}", login(&pull.author), ago(timestamp(&pull.created_at), t)))),
                ),
        )
}
