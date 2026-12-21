//! The island's « Git » panel, for the local tab shown: the repository of its folder (or each
//! repository of a folder holding several), its branch (a menu to switch, create, fetch), the files
//! changed and the history; a file picked shows in place of the terminals, its two versions side by
//! side, behind the strip of the tab. See app/git.rs for egui's.

use std::cell::Cell;
use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, ClickEvent, ClipboardItem, Context, Entity, FontWeight, HighlightStyle, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, ScrollStrategy, ScrollWheelEvent, StyledText,
    Subscription, UniformListScrollHandle, Window, canvas, div, point, prelude::*, px, relative, uniform_list,
};

use super::tree::tooltip;
use super::{Shell, with_alpha_hsla};
use crate::codetext::{self, Kind, Syntax};
use crate::gitcore::*;
use crate::ui::Look;
use crate::ui::colors::{Glass, danger, hsla};
use crate::ui::field::{Field, FieldEvent};
use crate::ui::icons::icon;

const FILE_ROW_H: f32 = 26.;
const COMMIT_ROW_H: f32 = 50.;
const DIFF_ROW_H: f32 = 19.;
const DIFF_FONT: f32 = 12.5;
const GUTTER: f32 = 46.;
const MAP_W: f32 = 46.;
const BAR_H: f32 = 11.;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Changes,
    History,
    /// The repository's GitHub issues.
    Issues,
    /// Its pull requests (merge requests on GitLab).
    Pulls,
}

/// Work done on a thread, for a repository.
enum Job {
    Status,
    Log(usize),
    /// A file, and for a commit: the commit and its first parent.
    Diff(FileChange, Option<(String, Option<String>)>),
    Commit(String, Option<String>),
    Branches,
    Op(Op),
}

enum Msg {
    Status(Result<(Head, Vec<FileChange>), String>),
    Diff(DiffKey, Result<Diff, String>),
    Log(Result<Vec<Commit>, String>),
    Branches(Result<Branches, String>),
    Commit(String, Result<(String, Vec<FileChange>), String>),
    Op(Op, Result<(), String>),
}

impl Job {
    fn run(self, root: &Path) -> Msg {
        match self {
            Job::Status => Msg::Status(read_status(root)),
            Job::Log(limit) => Msg::Log(read_log(root, limit)),
            Job::Diff(change, commit) => {
                let diff = read_diff(root, &change, commit.as_ref().map(|(h, p)| (h.as_str(), p.as_deref())));
                Msg::Diff((commit.map(|(h, _)| h), change.path), diff)
            }
            Job::Commit(hash, parent) => {
                let detail = read_commit(root, &hash, parent.as_deref());
                Msg::Commit(hash, detail)
            }
            Job::Branches => Msg::Branches(read_branches(root)),
            Job::Op(op) => {
                let result = run_op(root, &op);
                Msg::Op(op, result)
            }
        }
    }
}

/// A commit picked in the history.
struct OpenCommit {
    commit: Commit,
    /// Its message and files, once read.
    detail: Option<Result<(String, Vec<FileChange>), String>>,
    file: Option<String>,
}

/// What is being dragged in the comparison.
#[derive(Clone, Copy)]
pub(super) enum GitDrag {
    /// Where the two versions meet.
    Split,
    /// The map of the file.
    Map,
    /// A sideways bar: where the pointer was, and the scroll then.
    Bar { x: f32, from: f32, per_px: f32 },
}

/// A repository.
pub(super) struct Repo {
    root: PathBuf,
    mode: Mode,
    head: Head,
    files: Vec<FileChange>,
    /// The list was read once (before that, « loading »).
    loaded: bool,
    error: Option<String>,
    selected: Option<String>,
    status_running: bool,
    last_status: Option<Instant>,
    /// The history: the latest `limit` commits of the branch, filtered by `search`.
    commits: Rc<Vec<Commit>>,
    limit: usize,
    log_loaded: bool,
    log_running: bool,
    log_error: Option<String>,
    search: Option<(Entity<Field>, Subscription)>,
    commit: Option<OpenCommit>,
    diff: Option<(DiffKey, Rc<Result<Diff, String>>)>,
    diff_running: bool,
    /// The change shown last (↑ ↓), where the versions meet (a fraction), how far both are scrolled
    /// sideways.
    hunk: usize,
    split: f32,
    hscroll: f32,
    scroll: UniformListScrollHandle,
    /// Where the comparison and its map were drawn last.
    code: Rc<Cell<Bounds<Pixels>>>,
    map: Rc<Cell<Bounds<Pixels>>>,
    /// The branch menu: the branches (read when it opens), what is typed in it.
    branches: Option<Result<Branches, String>>,
    branch_menu: Option<(Entity<Field>, Subscription)>,
    op_running: bool,
    /// What the last switch, creation or fetch gave (true: failed), and when.
    notice: Option<(String, bool, Instant)>,
    /// Its issues and pull requests, made when their tab first shows.
    pub(super) issues: Option<super::forge::Issues>,
    pub(super) pulls: Option<super::forge::Pulls>,
}

impl Repo {
    fn new(root: PathBuf) -> Self {
        Self {
            root,
            mode: Mode::Changes,
            head: Head::default(),
            files: Vec::new(),
            loaded: false,
            error: None,
            selected: None,
            status_running: false,
            last_status: None,
            commits: Rc::new(Vec::new()),
            limit: LOG_PAGE,
            log_loaded: false,
            log_running: false,
            log_error: None,
            search: None,
            commit: None,
            diff: None,
            diff_running: false,
            hunk: 0,
            split: 0.5,
            hscroll: 0.,
            scroll: UniformListScrollHandle::new(),
            code: Rc::new(Cell::new(Bounds::default())),
            map: Rc::new(Cell::new(Bounds::default())),
            branches: None,
            branch_menu: None,
            op_running: false,
            notice: None,
            issues: None,
            pulls: None,
        }
    }

    fn name(&self) -> String {
        self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn refresh(&mut self) -> Vec<Job> {
        self.last_status = Some(Instant::now());
        let mut jobs = Vec::new();
        if !self.status_running {
            self.status_running = true;
            jobs.push(Job::Status);
        }
        match self.mode {
            // The file shown may have changed too.
            Mode::Changes => {
                if let Some(change) = self.selected.as_ref().and_then(|p| self.files.iter().find(|f| &f.path == p)).cloned() {
                    jobs.extend(self.load_diff(change, None));
                }
            }
            // A commit typed in the terminal, another branch.
            Mode::History => jobs.extend(self.load_log()),
            Mode::Issues | Mode::Pulls => {}
        }
        jobs
    }

    fn tick(&mut self) -> Vec<Job> {
        if self.last_status.is_none_or(|at| at.elapsed() >= REFRESH) { self.refresh() } else { Vec::new() }
    }

    fn load_log(&mut self) -> Option<Job> {
        if self.log_running {
            return None;
        }
        self.log_running = true;
        Some(Job::Log(self.limit))
    }

    fn load_diff(&mut self, change: FileChange, commit: Option<(String, Option<String>)>) -> Option<Job> {
        if self.diff_running {
            return None;
        }
        self.diff_running = true;
        Some(Job::Diff(change, commit))
    }

    fn open_commit(&mut self, commit: Commit) -> Job {
        let job = Job::Commit(commit.hash.clone(), commit.parent.clone());
        self.commit = Some(OpenCommit { commit, detail: None, file: None });
        job
    }

    /// Shows a file of the commit open.
    fn pick_commit_file(&mut self, path: String) -> Option<Job> {
        let open = self.commit.as_mut()?;
        let Some(Ok((_, files))) = &open.detail else { return None };
        let change = files.iter().find(|f| f.path == path).cloned()?;
        open.file = Some(path);
        let source = (open.commit.hash.clone(), open.commit.parent.clone());
        self.reset_diff();
        self.load_diff(change, Some(source))
    }

    fn pick_change(&mut self, change: FileChange) -> Option<Job> {
        if self.mode == Mode::Changes && self.selected.as_ref() == Some(&change.path) {
            return None;
        }
        self.mode = Mode::Changes;
        self.selected = Some(change.path.clone());
        self.reset_diff();
        self.load_diff(change, None)
    }

    fn reset_diff(&mut self) {
        self.diff = None;
        self.hunk = 0;
        self.hscroll = 0.;
        self.diff_running = false;
        self.scroll = UniformListScrollHandle::new();
    }

    fn start(&mut self, op: Op) -> Option<Job> {
        if self.op_running {
            return None;
        }
        self.op_running = true;
        self.notice = None;
        Some(Job::Op(op))
    }

    fn apply(&mut self, msg: &Msg, t: &crate::i18n::Strings) -> Vec<Job> {
        let mut jobs = Vec::new();
        match msg {
            Msg::Status(Ok((head, files))) => {
                self.head = head.clone();
                self.files = files.clone();
                self.error = None;
                self.loaded = true;
                self.status_running = false;
                // A file committed or reverted meanwhile: nothing to show for it any more.
                if self.selected.as_ref().is_some_and(|p| !self.files.iter().any(|f| &f.path == p)) {
                    self.selected = None;
                    if self.mode == Mode::Changes {
                        self.diff = None;
                    }
                }
            }
            Msg::Status(Err(e)) => {
                self.error = Some(e.clone());
                self.loaded = true;
                self.status_running = false;
            }
            Msg::Diff(key, diff) => {
                self.diff_running = false;
                if self.current_key().as_ref() == Some(key) {
                    // Read again unchanged: the scroll position stays.
                    if self.diff.as_ref().is_none_or(|(k, d)| k != key || **d != *diff) {
                        self.diff = Some((key.clone(), Rc::new(diff.clone())));
                    }
                }
            }
            Msg::Log(result) => {
                self.log_running = false;
                self.log_loaded = true;
                match result {
                    Ok(commits) => {
                        if **commits != *self.commits {
                            self.commits = Rc::new(commits.clone());
                        }
                        self.log_error = None;
                    }
                    Err(e) => self.log_error = Some(e.clone()),
                }
            }
            Msg::Branches(result) => self.branches = Some(result.clone()),
            Msg::Commit(hash, detail) => {
                let Some(open) = self.commit.as_mut().filter(|o| &o.commit.hash == hash) else { return jobs };
                let first = detail.as_ref().ok().and_then(|(_, files)| files.first()).map(|f| f.path.clone());
                open.detail = Some(detail.clone());
                // Its first file shown right away.
                if let Some(path) = first {
                    jobs.extend(self.pick_commit_file(path));
                }
            }
            Msg::Op(op, result) => {
                self.op_running = false;
                let text = match (op, result) {
                    (_, Err(e)) => Err(e.clone()),
                    (Op::Switch(b), Ok(())) => Ok(t.git_switched.replace("{name}", b)),
                    // "origin/feature" is checked out as "feature".
                    (Op::Track(r), Ok(())) => Ok(t.git_switched.replace("{name}", r.split_once('/').map_or(r.as_str(), |(_, b)| b))),
                    (Op::Create(b), Ok(())) => Ok(t.git_created.replace("{name}", b)),
                    (Op::Fetch, Ok(())) => Ok(t.git_fetched.to_owned()),
                };
                self.notice = Some(match text {
                    Ok(text) => (text, false, Instant::now()),
                    Err(e) => (e, true, Instant::now()),
                });
                self.branches = None;
                self.last_status = None;
                if self.log_loaded {
                    jobs.extend(self.load_log());
                }
            }
        }
        jobs
    }

    /// The comparison that should be shown.
    fn current_key(&self) -> Option<DiffKey> {
        match self.mode {
            Mode::Changes => self.selected.clone().map(|p| (None, p)),
            Mode::History => self.commit.as_ref().and_then(|o| o.file.clone().map(|p| (Some(o.commit.hash.clone()), p))),
            Mode::Issues => None,
            Mode::Pulls => self.pulls.as_ref().and_then(|p| p.shown_file()).map(|(head, _, change)| (Some(head), change.path)),
        }
    }

    /// Reads the comparison of the pull request's file picked: from where it left its base to its last
    /// commit.
    fn load_pull_file(&mut self) -> Option<Job> {
        let (head, base, change) = self.pulls.as_ref().and_then(|p| p.shown_file())?;
        self.load_diff(change, Some((head, Some(base))))
    }

    /// The mode picked from its tabs: what was shown in it, shown again.
    fn switch_mode(&mut self, mode: Mode) -> Vec<Job> {
        let mut jobs = Vec::new();
        if mode == self.mode {
            return jobs;
        }
        self.mode = mode;
        self.reset_diff();
        if mode == Mode::History && !self.log_loaded {
            jobs.extend(self.load_log());
        }
        match (mode, self.current_key()) {
            (Mode::Changes, Some((_, path))) => {
                if let Some(change) = self.files.iter().find(|f| f.path == path).cloned() {
                    jobs.extend(self.load_diff(change, None));
                }
            }
            (Mode::History, Some((_, path))) => jobs.extend(self.pick_commit_file(path)),
            (Mode::Pulls, Some(_)) => jobs.extend(self.load_pull_file()),
            _ => {}
        }
        jobs
    }

    /// The file compared (its name), when one is.
    fn picked(&self) -> Option<String> {
        let name = |p: &str| p.rsplit('/').next().unwrap_or(p).to_owned();
        match self.mode {
            Mode::Changes => self.selected.as_deref().map(name),
            Mode::History => self.commit.as_ref().map(|c| c.file.as_deref().map(name).unwrap_or_else(|| c.commit.short.clone())),
            Mode::Issues => self.issues.as_ref().and_then(|i| i.picked()),
            Mode::Pulls => self.pulls.as_ref().and_then(|p| p.picked()),
        }
    }

    fn unpick(&mut self) {
        self.selected = None;
        self.commit = None;
        if let Some(i) = &mut self.issues {
            i.unpick();
        }
        if let Some(p) = &mut self.pulls {
            p.unpick();
        }
        self.reset_diff();
    }
}

/// The git side of a local tab: its repository, or the repositories of its folder.
pub(super) struct GitSide {
    root: PathBuf,
    top: Repo,
    /// A folder holding repositories (not one itself): each one, listed together.
    repos: Vec<Repo>,
    /// The repository shown on its own (its history, its branches), from that list.
    open_repo: Option<usize>,
    /// The repository of the file compared, in that list.
    picked_repo: Option<usize>,
    folded: HashSet<PathBuf>,
}

impl GitSide {
    fn open(root: PathBuf) -> Self {
        let repos = if root.join(".git").exists() { Vec::new() } else { child_repos(&root).into_iter().map(Repo::new).collect() };
        Self { top: Repo::new(root.clone()), root, repos, open_repo: None, picked_repo: None, folded: HashSet::new() }
    }

    /// The repository whose file is compared (or which is shown on its own).
    fn shown(&self) -> Option<&Repo> {
        if self.repos.is_empty() {
            return Some(&self.top);
        }
        self.open_repo.or(self.picked_repo).and_then(|i| self.repos.get(i))
    }

    fn shown_mut(&mut self) -> Option<&mut Repo> {
        if self.repos.is_empty() {
            return Some(&mut self.top);
        }
        self.open_repo.or(self.picked_repo).and_then(|i| self.repos.get_mut(i))
    }

    pub(super) fn picked(&self) -> Option<String> {
        self.shown()?.picked()
    }

    fn unpick(&mut self) {
        if let Some(repo) = self.shown_mut() {
            repo.unpick();
        }
        if self.open_repo.is_none() {
            self.picked_repo = None;
        }
    }

    /// The repositories of the folder, as they are on disk (cloned or removed meanwhile).
    fn sync_repos(&mut self) {
        let found = child_repos(&self.root);
        if !found.is_empty() && found.iter().ne(self.repos.iter().map(|r| &r.root)) {
            let picked = self.picked_repo.and_then(|i| self.repos.get(i)).map(|r| r.root.clone());
            let mut old: std::collections::HashMap<PathBuf, Repo> = self.repos.drain(..).map(|r| (r.root.clone(), r)).collect();
            self.repos = found.into_iter().map(|root| old.remove(&root).unwrap_or_else(|| Repo::new(root))).collect();
            self.picked_repo = picked.and_then(|p| self.repos.iter().position(|r| r.root == p));
            self.open_repo = None;
        }
    }

    fn all_mut(&mut self) -> impl Iterator<Item = &mut Repo> {
        std::iter::once(&mut self.top).chain(self.repos.iter_mut())
    }
}

/// The colors of a comparison.
#[derive(Clone)]
struct Palette {
    text: Hsla,
    muted: Hsla,
    red: Hsla,
    green: Hsla,
    blank: Hsla,
    edge: Hsla,
    kinds: [Hsla; 7],
}

fn kind_index(k: Kind) -> usize {
    match k {
        Kind::Text => 0,
        Kind::Comment => 1,
        Kind::Str => 2,
        Kind::Number => 3,
        Kind::Keyword => 4,
        Kind::Key => 5,
        Kind::Tag => 6,
    }
}

impl Shell {
    /// The git side of the local tab shown, opened on the repository of its folder (None: not in one).
    fn git_side(&mut self, cx: &mut Context<Self>) -> Option<&mut GitSide> {
        let root = git_root(&self.tree_root(cx))?;
        let tab = self.tabs.get_mut(self.active).filter(|t| t.ssh.is_none() && t.db.is_none())?;
        if tab.git.as_ref().is_none_or(|g| g.root != root) {
            tab.git = Some(GitSide::open(root));
            tab.show_diff = false;
        }
        tab.git.as_mut()
    }

    fn active_git(&mut self) -> Option<&mut GitSide> {
        self.tabs.get_mut(self.active)?.git.as_mut()
    }

    /// The repository at `root` in the tab shown.
    pub(super) fn repo_mut(&mut self, root: &Path) -> Option<&mut Repo> {
        self.active_git()?.all_mut().find(|r| r.root == root)
    }

    pub(super) fn repo_ref(&self, root: &Path) -> Option<&Repo> {
        let side = self.tabs.get(self.active)?.git.as_ref()?;
        std::iter::once(&side.top).chain(side.repos.iter()).find(|r| r.root == root)
    }

    /// A file of the pull request open was picked: its comparison read.
    pub(super) fn pull_file_picked(&mut self, root: &Path, cx: &mut Context<Self>) {
        let job = self.repo_mut(root).and_then(|r| {
            r.reset_diff();
            r.load_pull_file()
        });
        self.git_jobs(root, job, cx);
    }

    /// The folder's branch changed (a pull request checked out or merged): read again.
    pub(super) fn repo_moved(&mut self, root: &Path, cx: &mut Context<Self>) {
        let job = self.repo_mut(root).and_then(|r| {
            r.last_status = None;
            if r.log_loaded { r.load_log() } else { None }
        });
        self.git_jobs(root, job, cx);
    }

    /// Runs the jobs on threads; what they give comes back to every view of that repository.
    fn git_jobs(&mut self, root: &Path, jobs: impl IntoIterator<Item = Job>, cx: &mut Context<Self>) {
        for job in jobs {
            let root = root.to_path_buf();
            cx.spawn(async move |this, cx| {
                let r = root.clone();
                let msg = cx.background_executor().spawn(async move { job.run(&r) }).await;
                let _ = this.update(cx, |this, cx| {
                    let t = this.config.settings.language.strings();
                    let mut more = Vec::new();
                    for repo in this.tabs.iter_mut().filter_map(|t| t.git.as_mut()).flat_map(GitSide::all_mut).filter(|r| r.root == root) {
                        more.extend(repo.apply(&msg, t));
                    }
                    this.git_jobs(&root, more, cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Reads what changed, now and then, while the panel shows.
    fn git_tick(&mut self, cx: &mut Context<Self>) {
        let Some(side) = self.active_git() else { return };
        let mut work = Vec::new();
        if side.repos.is_empty() {
            work.push((side.top.root.clone(), side.top.tick()));
        } else {
            side.sync_repos();
            for repo in &mut side.repos {
                work.push((repo.root.clone(), repo.tick()));
            }
        }
        for (root, jobs) in work {
            self.git_jobs(&root, jobs, cx);
        }
        if !self.git_timer {
            self.git_timer = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(REFRESH).await;
                let _ = this.update(cx, |this, cx| {
                    this.git_timer = false;
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Something picked: shown in place of the terminals.
    fn show_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.show_diff = true;
            tab.doc = None;
        }
        window.focus(&self.focus);
        cx.notify();
    }

    /// The comparison closed: back to the terminals.
    pub(super) fn close_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.show_diff = false;
            if let Some(g) = tab.git.as_mut() {
                g.unpick();
            }
        }
        self.focus_pane(window, cx);
        cx.notify();
    }

    // The panel.

    pub(super) fn git_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        if self.git_side(cx).is_none() {
            return div().p(px(10.)).text_size(px(12.5)).text_color(g.muted).child(t.ws_no_repo).into_any_element();
        }
        self.git_tick(cx);
        let side = self.active_git().expect("opened above");
        let single = side.repos.is_empty() || side.open_repo.is_some();
        if !single {
            return self.repos_panel(&g, cx);
        }
        let nested = !side.repos.is_empty();
        let root = side.shown().map(|r| r.root.clone()).unwrap_or_default();
        self.repo_panel(&root, nested, &g, window, cx)
    }

    /// A folder of repositories: each one with its files changed (folded on a click).
    fn repos_panel(&mut self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let look = cx.global::<Look>().clone();
        let side = self.active_git().expect("shown");
        let count = t.git_repos.replace("{n}", &side.repos.len().to_string());
        let header = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(4.))
            .child(icon("git-branch", 15., g.accent))
            .child(div().flex_1().min_w_0().text_size(px(12.5)).text_color(g.muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(count))
            .child(small_icon(g, "git-repos-refresh", "refresh").tooltip(tooltip(t.git_refresh)).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(side) = this.active_git() {
                    for repo in &mut side.repos {
                        repo.last_status = None;
                    }
                }
                cx.notify();
            })));
        let mut list = div().id("git-repos").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(2.));
        for (i, repo) in side.repos.iter().enumerate() {
            let folded = side.folded.contains(&repo.root);
            let root = repo.root.clone();
            let mut name = div().flex().items_center().gap(px(6.)).flex_1().min_w_0().overflow_hidden().child(div().text_size(px(13.)).whitespace_nowrap().child(repo.name()));
            if repo.loaded && repo.error.is_none() {
                name = name.child(branch_label(&repo.head, &look, t, 11.5));
            }
            let badge = if !repo.loaded {
                Some(div().text_size(px(11.)).text_color(g.muted).child("…").into_any_element())
            } else if !repo.files.is_empty() {
                Some(count_badge(g, repo.files.len()).into_any_element())
            } else {
                None
            };
            let (r1, r2) = (root.clone(), root.clone());
            list = list.child(
                div()
                    .id(("git-repo", i))
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(4.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(g.hover))
                    .tooltip(tooltip(repo.root.display().to_string()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(side) = this.active_git()
                            && !side.folded.remove(&r1)
                        {
                            side.folded.insert(r1.clone());
                        }
                        cx.notify();
                    }))
                    .child(icon(if folded { "chevron-right" } else { "chevron-down" }, 13., g.muted))
                    .child(name)
                    .children(badge)
                    .child(small_icon(g, ("git-repo-open", i), "chevron-right").tooltip(tooltip(t.git_open_repo)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        if let Some(side) = this.active_git() {
                            side.open_repo = side.repos.iter().position(|r| r.root == r2);
                        }
                        cx.notify();
                    }))),
            );
            if folded {
                continue;
            }
            if let Some(e) = &repo.error {
                list = list.child(div().pl(px(22.)).text_size(px(12.)).text_color(danger()).child(e.clone()));
            }
            for (k, change) in repo.files.iter().enumerate() {
                let selected = side.picked_repo == Some(i) && repo.mode == Mode::Changes && repo.selected.as_ref() == Some(&change.path);
                let (root, change2) = (root.clone(), change.clone());
                list = list.child(div().pl(px(16.)).child(file_row(("git-repo-file", i * 100_000 + k), change, selected, &look, t).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    let Some(side) = this.active_git() else { return };
                    let Some(i) = side.repos.iter().position(|r| r.root == root) else { return };
                    if let Some(old) = side.picked_repo.filter(|&j| j != i).and_then(|j| side.repos.get_mut(j)) {
                        old.unpick();
                    }
                    side.picked_repo = Some(i);
                    let jobs = side.repos[i].pick_change(change2.clone());
                    this.git_jobs(&root, jobs, cx);
                    this.show_diff(window, cx);
                }))));
            }
        }
        div().flex().flex_col().gap(px(6.)).flex_1().min_h_0().child(header).child(list).into_any_element()
    }

    /// A repository: its name and branch, then the list of the mode picked.
    fn repo_panel(&mut self, root: &Path, nested: bool, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let look = cx.global::<Look>().clone();
        self.ensure_git_fields(root, window, cx);
        let Some(repo) = self.repo_mut(root) else { return div().into_any_element() };
        if repo.notice.as_ref().is_some_and(|(_, failed, at)| !failed && at.elapsed() > Duration::from_secs(5)) {
            repo.notice = None;
        }
        let ready = repo.loaded && repo.error.is_none();
        // The issues and pull requests, made (and read) when their tab shows.
        let forge = match repo.mode {
            Mode::Issues if ready => Some(self.issues_side(root, window, cx)),
            Mode::Pulls if ready => Some(self.pulls_side(root, cx)),
            _ => None,
        };
        let Some(repo) = self.repo_ref(root) else { return div().into_any_element() };

        // First line: the repository (back to the folder's list when one of them), fetch, refresh.
        let (rf, rr) = (root.to_path_buf(), root.to_path_buf());
        let lead = if nested {
            small_icon(g, "git-back", "arrow-up")
                .tooltip(tooltip(t.git_all_repos))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if let Some(side) = this.active_git() {
                        side.open_repo = None;
                    }
                    cx.notify();
                }))
                .into_any_element()
        } else {
            icon("git-branch", 15., g.accent).into_any_element()
        };
        let busy = (repo.status_running && !repo.loaded) || repo.op_running;
        let line = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(4.))
            .child(lead)
            .child(div().flex_1().min_w_0().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().overflow_hidden().text_ellipsis().child(repo.name()))
            .when(busy, |d| d.child(div().text_size(px(11.)).text_color(g.muted).child("…")))
            .child(small_icon(g, "git-fetch", "fetch").tooltip(tooltip(t.git_fetch)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let job = this.repo_mut(&rf).and_then(|r| r.start(Op::Fetch));
                this.git_jobs(&rf, job, cx);
                cx.notify();
            })))
            .child(small_icon(g, "git-refresh", "refresh").tooltip(tooltip(t.git_refresh)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(r) = this.repo_mut(&rr) {
                    r.last_status = None;
                }
                cx.notify();
            })));

        // Second line: the branch (a menu to switch), how far from the server, how many files changed.
        let branch = (repo.loaded && repo.error.is_none()).then(|| {
            let detached = repo.head.branch.is_empty();
            let name = if detached { t.git_detached.to_owned() } else { repo.head.branch.clone() };
            let open = repo.branch_menu.is_some();
            let rb = root.to_path_buf();
            let upstream = repo.head.upstream.clone().unwrap_or_default();
            let mut tip = Vec::new();
            if repo.head.ahead > 0 {
                tip.push(t.git_ahead.replace("{n}", &repo.head.ahead.to_string()).replace("{upstream}", &upstream));
            }
            if repo.head.behind > 0 {
                tip.push(t.git_behind.replace("{n}", &repo.head.behind.to_string()).replace("{upstream}", &upstream));
            }
            let theme = &look.theme;
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(4.))
                .child(
                    div()
                        .id("git-branch")
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .min_w_0()
                        .px(px(9.))
                        .py(px(3.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(g.edge)
                        .cursor_pointer()
                        .when(open, |d| d.bg(g.hover))
                        .hover(|s| s.bg(g.hover))
                        .tooltip(tooltip(t.git_branch_tip))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.toggle_branch_menu(&rb, window, cx)))
                        .child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().font_family(crate::ui::pane::mono_font()).text_size(px(12.)).text_color(if detached { hsla(theme.ansi[3]) } else { g.accent }).child(name))
                        .child(icon("chevron-down", 12., g.muted)),
                )
                .when(!tip.is_empty(), |d| {
                    d.child(
                        div()
                            .id("git-ahead")
                            .flex()
                            .gap(px(4.))
                            .font_family(crate::ui::pane::mono_font())
                            .text_size(px(11.5))
                            .tooltip(tooltip(tip.join("\n")))
                            .when(repo.head.ahead > 0, |d| d.child(div().text_color(hsla(theme.ansi[2])).child(format!("↑{}", repo.head.ahead))))
                            .when(repo.head.behind > 0, |d| d.child(div().text_color(hsla(theme.ansi[3])).child(format!("↓{}", repo.head.behind)))),
                    )
                })
                .child(div().flex_1())
                .when(!repo.files.is_empty(), |d| d.child(div().id("git-count").tooltip(tooltip(t.git_changes.replace("{n}", &repo.files.len().to_string()))).child(count_badge(g, repo.files.len()))))
        });
        let menu = repo.branch_menu.as_ref().map(|(field, _)| self.branch_menu_el(repo, field, g, cx));

        // What the last switch or fetch gave.
        let notice = repo.notice.clone().map(|(text, failed, _)| {
            let color = if failed { hsla(look.theme.ansi[1]) } else { hsla(look.theme.ansi[2]) };
            let rn = root.to_path_buf();
            div()
                .flex()
                .items_start()
                .gap(px(6.))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(8.))
                .bg(with_alpha_hsla(color, 0.12))
                .text_size(px(12.))
                .text_color(color)
                .child(div().flex_1().min_w_0().child(text))
                .child(small_icon(g, "git-notice-close", "x").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(r) = this.repo_mut(&rn) {
                        r.notice = None;
                    }
                    cx.notify();
                })))
        });

        let body: AnyElement = if let Some(e) = &repo.error {
            let text = if e.contains("No such file") || e.contains("not found") || e.contains("introuvable") { t.git_missing.to_owned() } else { e.clone() };
            div().px(px(6.)).text_size(px(12.5)).text_color(hsla(look.theme.ansi[1])).child(text).into_any_element()
        } else if !repo.loaded {
            div().px(px(6.)).text_size(px(12.5)).text_color(g.muted).child(t.git_loading).into_any_element()
        } else {
            let tabs = self.mode_tabs(root, repo.mode, g, cx);
            let list = match repo.mode {
                Mode::Changes => self.changes_list(repo, &look, cx),
                Mode::History if repo.commit.is_some() => self.commit_list(repo, &look, cx),
                Mode::History => self.history_list(repo, &look, cx),
                Mode::Issues | Mode::Pulls => forge.unwrap_or_else(|| div().into_any_element()),
            };
            div().flex().flex_col().gap(px(6.)).flex_1().min_h_0().child(tabs).child(list).into_any_element()
        };
        div().flex().flex_col().gap(px(6.)).flex_1().min_h_0().child(line).children(branch).children(menu).children(notice).child(body).into_any_element()
    }

    /// The fields of the repository shown (the history's search), made once.
    fn ensure_git_fields(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        if self.repo_mut(root).is_some_and(|r| r.search.is_none()) {
            let field = cx.new(|cx| Field::new(t.git_search_commits, cx));
            let sub = cx.subscribe_in(&field, window, |_, _, _: &FieldEvent, _, cx| cx.notify());
            if let Some(r) = self.repo_mut(root) {
                r.search = Some((field, sub));
            }
        }
    }

    /// "Changes | History | Issues | PRs" above the list.
    fn mode_tabs(&self, root: &Path, mode: Mode, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let tabs = [(Mode::Changes, t.git_tab_changes), (Mode::History, t.git_tab_history), (Mode::Issues, t.git_tab_issues), (Mode::Pulls, t.git_tab_pulls)];
        div()
            .flex()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(10.))
            .bg(g.hover)
            .children(tabs.into_iter().enumerate().map(|(k, (m, full))| {
                let on = m == mode;
                let root = root.to_path_buf();
                div()
                    .id(("git-mode", k))
                    .flex_1()
                    .min_w_0()
                    .py(px(4.))
                    .rounded(px(8.))
                    .flex()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(12.))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .when(on, |d| d.bg(g.picked).text_color(g.text).font_weight(FontWeight::SEMIBOLD))
                    .when(!on, |d| d.text_color(g.muted).hover(|s| s.text_color(g.text)))
                    .tooltip(tooltip(full))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let jobs = this.repo_mut(&root).map(|r| r.switch_mode(m)).unwrap_or_default();
                        this.git_jobs(&root, jobs, cx);
                        cx.notify();
                    }))
                    .child(t.git_tabs_short[k])
            }))
            .into_any_element()
    }

    /// The files changed now; the one picked, compared with the last commit.
    fn changes_list(&self, repo: &Repo, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let g = &look.glass;
        if repo.files.is_empty() {
            return div().px(px(6.)).text_size(px(12.5)).text_color(g.muted).child(t.git_no_changes).into_any_element();
        }
        let root = repo.root.clone();
        div()
            .id("git-files")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(repo.files.iter().enumerate().map(|(k, change)| {
                let (root, change2) = (root.clone(), change.clone());
                file_row(("git-file", k), change, repo.selected.as_ref() == Some(&change.path), look, t).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    let jobs = this.repo_mut(&root).and_then(|r| r.pick_change(change2.clone()));
                    this.git_jobs(&root, jobs, cx);
                    this.show_diff(window, cx);
                }))
            }))
            .into_any_element()
    }

    /// The commits of the branch, searchable.
    fn history_list(&self, repo: &Repo, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let g = &look.glass;
        let search = repo.search.as_ref().map(|(f, _)| f.clone());
        let field = search.clone().map(|f| div().px(px(8.)).py(px(4.)).rounded(px(10.)).bg(g.hover).border_1().border_color(g.edge).text_size(px(12.5)).child(f));
        let body: AnyElement = if !repo.log_loaded {
            div().px(px(6.)).text_size(px(12.5)).text_color(g.muted).child(t.git_loading_history).into_any_element()
        } else if let Some(e) = &repo.log_error {
            div().px(px(6.)).text_size(px(12.)).text_color(danger()).child(e.clone()).into_any_element()
        } else if repo.commits.is_empty() {
            div().px(px(6.)).text_size(px(12.5)).text_color(g.muted).child(t.git_no_commits).into_any_element()
        } else {
            let needle = search.map(|f| f.read(cx).text().trim().to_lowercase()).unwrap_or_default();
            let commits = repo.commits.clone();
            let shown: Rc<Vec<usize>> = Rc::new(
                (0..commits.len())
                    .filter(|&i| {
                        let c = &commits[i];
                        needle.is_empty() || c.subject.to_lowercase().contains(&needle) || c.author.to_lowercase().contains(&needle) || c.hash.starts_with(&needle)
                    })
                    .collect(),
            );
            // All read so far: maybe more before.
            let more = commits.len() >= repo.limit;
            let root = repo.root.clone();
            uniform_list(
                "git-log",
                shown.len() + more as usize,
                cx.processor(move |this, range: Range<usize>, _window, cx| {
                    let look = cx.global::<Look>().clone();
                    let t = this.config.settings.language.strings();
                    range
                        .map(|i| match shown.get(i) {
                            Some(&k) => {
                                let commit = commits[k].clone();
                                let root = root.clone();
                                commit_row(i, &commits[k], &look, t)
                                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                        let job = this.repo_mut(&root).map(|r| {
                                            r.reset_diff();
                                            r.open_commit(commit.clone())
                                        });
                                        this.git_jobs(&root, job, cx);
                                        this.show_diff(window, cx);
                                    }))
                                    .into_any_element()
                            }
                            None => {
                                let root = root.clone();
                                div()
                                    .h(px(COMMIT_ROW_H))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .id("git-more")
                                            .px(px(14.))
                                            .py(px(5.))
                                            .rounded_full()
                                            .bg(look.glass.hover)
                                            .cursor_pointer()
                                            .text_size(px(12.))
                                            .hover(|s| s.bg(look.glass.picked))
                                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                                let job = this.repo_mut(&root).and_then(|r| {
                                                    r.limit += LOG_PAGE;
                                                    r.load_log()
                                                });
                                                this.git_jobs(&root, job, cx);
                                                cx.notify();
                                            }))
                                            .child(t.git_load_more),
                                    )
                                    .into_any_element()
                            }
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .flex_1()
            .min_h_0()
            .into_any_element()
        };
        div().flex().flex_col().gap(px(6.)).flex_1().min_h_0().children(field).child(body).into_any_element()
    }

    /// The commit open: back to the history, its message, author and files.
    fn commit_list(&self, repo: &Repo, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let g = &look.glass;
        let Some(open) = &repo.commit else { return div().into_any_element() };
        let c = &open.commit;
        let (r1, root) = (repo.root.clone(), repo.root.clone());
        let mut list = div()
            .id("git-commit")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(4.))
            .child(
                div()
                    .id("git-commit-back")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .py(px(3.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .text_color(g.muted)
                    .hover(|s| s.text_color(g.text))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if let Some(r) = this.repo_mut(&r1) {
                            r.commit = None;
                            r.reset_diff();
                        }
                        if let Some(tab) = this.tabs.get_mut(this.active) {
                            tab.show_diff = false;
                        }
                        this.focus_pane(window, cx);
                        cx.notify();
                    }))
                    .child(format!("←  {}", t.git_tab_history)),
            )
            .child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).child(c.subject.clone()));
        // The message below its first line.
        if let Some(Ok((message, _))) = &open.detail {
            let rest = message.split_once('\n').map(|(_, r)| r.trim()).unwrap_or("");
            if !rest.is_empty() {
                list = list.child(div().text_size(px(12.)).text_color(g.text).child(rest.to_owned()));
            }
        }
        let hash = c.hash.clone();
        list = list
            .child(div().id("git-commit-author").pt(px(4.)).text_size(px(12.)).tooltip(tooltip(c.email.clone())).child(c.author.clone()))
            .child(div().text_size(px(11.5)).text_color(g.muted).child(format!("{}  ·  {}", date(c.time, "%Y-%m-%d %H:%M"), ago(c.time, t))))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().id("git-commit-hash").font_family(crate::ui::pane::mono_font()).text_size(px(11.5)).text_color(g.accent).tooltip(tooltip(c.hash.clone())).child(c.short.clone()))
                    .child(
                        div()
                            .id("git-copy-hash")
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(g.hover)
                            .cursor_pointer()
                            .text_size(px(11.))
                            .hover(|s| s.bg(g.picked))
                            .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(hash.clone()))))
                            .child(icon("copy", 11., g.muted))
                            .child(t.git_copy_hash),
                    ),
            )
            .when(c.merge, |d| d.child(div().text_size(px(11.5)).text_color(g.muted).child(t.git_merge_note)))
            .child(div().h(px(1.)).my(px(4.)).bg(g.edge));
        list = match &open.detail {
            None => list.child(div().text_size(px(12.)).text_color(g.muted).child(t.git_loading_commit)),
            Some(Err(e)) => list.child(div().text_size(px(12.)).text_color(danger()).child(e.clone())),
            Some(Ok((_, files))) => list.child(div().text_size(px(11.5)).text_color(g.muted).child(t.git_commit_files.replace("{n}", &files.len().to_string()))).children(files.iter().enumerate().map(|(k, change)| {
                let (root, path) = (root.clone(), change.path.clone());
                file_row(("git-commit-file", k), change, open.file.as_ref() == Some(&change.path), look, t).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    let job = this.repo_mut(&root).and_then(|r| if r.commit.as_ref().and_then(|o| o.file.as_ref()) == Some(&path) { None } else { r.pick_commit_file(path.clone()) });
                    this.git_jobs(&root, job, cx);
                    this.show_diff(window, cx);
                }))
            })),
        };
        list.into_any_element()
    }

    // The branch menu.

    fn toggle_branch_menu(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(repo) = self.repo_mut(root) else { return };
        if repo.branch_menu.take().is_some() {
            cx.notify();
            return;
        }
        repo.branches = None;
        let field = cx.new(|cx| Field::new(t.git_branch_filter, cx));
        let r = root.to_path_buf();
        let sub = cx.subscribe_in(&field, window, move |this, field, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Submit { .. } => {
                let typed = field.read(cx).text().trim().to_owned();
                this.branch_enter(&r, &typed, window, cx);
            }
            FieldEvent::Cancel => {
                if let Some(repo) = this.repo_mut(&r) {
                    repo.branch_menu = None;
                }
                window.focus(&this.focus);
                cx.notify();
            }
            _ => cx.notify(),
        });
        window.focus(&field.read(cx).focus.clone());
        if let Some(repo) = self.repo_mut(root) {
            repo.branch_menu = Some((field, sub));
        }
        self.git_jobs(root, Some(Job::Branches), cx);
        cx.notify();
    }

    /// A branch picked in the menu (or created): the menu closes.
    fn branch_op(&mut self, root: &Path, op: Result<Op, ()>, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(repo) = self.repo_mut(root) else { return };
        repo.branch_menu = None;
        let job = match op {
            Ok(op) => repo.start(op),
            Err(()) => {
                repo.notice = Some((t.git_bad_name.to_owned(), true, Instant::now()));
                None
            }
        };
        self.git_jobs(root, job, cx);
        window.focus(&self.focus);
        cx.notify();
    }

    /// Enter in the menu: the only branch left, or the new one.
    fn branch_enter(&mut self, root: &Path, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo_mut(root) else { return };
        let Some(Ok(branches)) = &repo.branches else { return };
        let (local, remote) = filter_branches(branches, name);
        let exists = branches.local.iter().any(|(b, _)| b == name);
        let op = match (local.as_slice(), remote.as_slice()) {
            ([], []) if !name.is_empty() && !exists => Some(create_op(name)),
            ([(b, _)], []) if *b != repo.head.branch => Some(Ok(Op::Switch(b.clone()))),
            ([], [r]) => Some(Ok(pick_remote(branches, r))),
            _ => None,
        };
        if let Some(op) = op {
            self.branch_op(root, op, window, cx);
        }
    }

    /// The branches, local then remote, filtered by what is typed; typing a new name offers to create it.
    fn branch_menu_el(&self, repo: &Repo, field: &Entity<Field>, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let name = field.read(cx).text().trim().to_owned();
        let mut menu = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(6.))
            .rounded(px(12.))
            .bg(g.pane_focused)
            .border_1()
            .border_color(g.edge)
            .child(div().px(px(8.)).py(px(4.)).rounded(px(8.)).bg(g.hover).border_1().border_color(g.edge).font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).child(field.clone()));
        let branches = match &repo.branches {
            None => return menu.child(div().p(px(6.)).text_size(px(12.)).text_color(g.muted).child(t.git_loading_branches)).into_any_element(),
            Some(Err(e)) => return menu.child(div().p(px(6.)).text_size(px(12.)).text_color(danger()).child(e.clone())).into_any_element(),
            Some(Ok(b)) => b,
        };
        let (local, remote) = filter_branches(branches, &name);
        let exists = branches.local.iter().any(|(b, _)| *b == name);
        let root = repo.root.clone();
        let item = |id: gpui::ElementId, label: String, side: String, color: Hsla, bold: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(7.))
                .cursor_pointer()
                .hover(|s| s.bg(g.hover))
                .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).text_color(color).when(bold, |d| d.font_weight(FontWeight::BOLD)).child(label))
                .child(div().flex_none().max_w(px(90.)).whitespace_nowrap().overflow_hidden().text_ellipsis().text_size(px(11.)).text_color(g.muted).child(side))
        };
        if !name.is_empty() && !exists {
            let (root, name2) = (root.clone(), name.clone());
            menu = menu.child(item("git-create".into(), t.git_create_branch.replace("{name}", &name), String::new(), g.accent, false).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.branch_op(&root, create_op(&name2), window, cx);
            })));
        }
        let heading = |text: &'static str| div().px(px(8.)).pt(px(4.)).text_size(px(11.)).text_color(g.muted).child(text);
        let mut list = div().id("git-branches").max_h(px(320.)).overflow_y_scroll().flex().flex_col();
        if !local.is_empty() {
            list = list.child(heading(t.git_local_branches));
        }
        for (k, (b, upstream)) in local.iter().enumerate() {
            let current = *b == repo.head.branch;
            let (root, b2) = (root.clone(), b.clone());
            list = list.child(item(("git-local", k).into(), b.clone(), upstream.clone(), if current { g.accent } else { g.text }, current).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                if current {
                    if let Some(r) = this.repo_mut(&root) {
                        r.branch_menu = None;
                    }
                    cx.notify();
                } else {
                    this.branch_op(&root, Ok(Op::Switch(b2.clone())), window, cx);
                }
            })));
        }
        if !remote.is_empty() {
            list = list.child(heading(t.git_remote_branches));
        }
        for (k, r) in remote.iter().enumerate() {
            let op = pick_remote(branches, r);
            let root = root.clone();
            list = list.child(item(("git-remote", k).into(), (*r).clone(), String::new(), g.muted, false).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.branch_op(&root, Ok(op.clone()), window, cx);
            })));
        }
        menu.child(list).into_any_element()
    }

    // The comparison, in place of the terminals.

    /// The strip's cell for the file compared, if any: its name.
    pub(super) fn diff_label(&self) -> Option<String> {
        self.tabs.get(self.active)?.git.as_ref()?.picked()
    }

    pub(super) fn diff_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tab = self.tabs.get(self.active)?;
        if !tab.show_diff {
            return None;
        }
        let side = tab.git.as_ref()?;
        // Nothing picked: the terminals.
        side.picked()?;
        let repo = side.shown()?;
        let t = self.config.settings.language.strings();
        let look = cx.global::<Look>().clone();
        let g = &look.glass;
        let frame = |content: AnyElement| div().size_full().flex().flex_col().rounded(px(18.)).overflow_hidden().bg(g.pane_focused).border_1().border_color(g.edge).child(content).into_any_element();
        let centered = |text: String, color: Hsla| div().size_full().flex().items_center().justify_center().p(px(24.)).text_size(px(13.5)).text_color(color).child(text).into_any_element();

        // What to compare, and its two labels.
        let (key, status, labels) = match repo.mode {
            Mode::Changes => {
                let Some(path) = repo.selected.clone() else {
                    return Some(frame(centered(if repo.files.is_empty() { t.git_all_committed } else { t.git_pick }.to_owned(), g.muted)));
                };
                let status = repo.files.iter().find(|f| f.path == path).map(|f| f.status);
                ((None, path), status, (t.git_before.to_owned(), t.git_after.to_owned()))
            }
            Mode::History => {
                let Some(open) = &repo.commit else { return Some(frame(centered(t.git_pick_commit.to_owned(), g.muted))) };
                let Some(path) = open.file.clone() else {
                    let text = if open.detail.is_none() { format!("{}  {}", t.git_loading_commit, open.commit.short) } else { t.git_pick.to_owned() };
                    return Some(frame(centered(text, g.muted)));
                };
                let status = match &open.detail {
                    Some(Ok((_, files))) => files.iter().find(|f| f.path == path).map(|f| f.status),
                    _ => None,
                };
                let short = |h: &str| h.chars().take(open.commit.short.len().max(7)).collect::<String>();
                let before = match &open.commit.parent {
                    Some(p) => t.git_before_commit.replace("{hash}", &short(p)),
                    None => t.git_before_root.to_owned(),
                };
                ((Some(open.commit.hash.clone()), path), status, (before, t.git_after_commit.replace("{hash}", &open.commit.short)))
            }
            Mode::Issues => return Some(self.issue_view(&repo.root, cx)),
            Mode::Pulls => {
                let pulls = repo.pulls.as_ref()?;
                let Some((head, base, change)) = pulls.shown_file() else { return Some(self.pull_view(&repo.root, cx)) };
                let n = pulls.number().unwrap_or(0).to_string();
                let short = |h: &str| h.chars().take(7).collect::<String>();
                let labels = (t.pulls_before.replace("{hash}", &short(&base)), t.pulls_after.replace("{n}", &n).replace("{hash}", &short(&head)));
                ((Some(head), change.path), Some(change.status), labels)
            }
        };
        let path = key.1.clone();
        let Some((_, diff)) = repo.diff.as_ref().filter(|(k, _)| *k == key) else {
            return Some(frame(centered(format!("{}  {path}", t.git_loading_diff), g.muted)));
        };
        let diff = diff.clone();
        let (rows_len, hunks, added, removed, widest) = match &*diff {
            Ok(Diff::Rows { rows, hunks, added, removed, widest }) => (rows.len(), hunks.clone(), *added, *removed, *widest),
            Ok(Diff::Binary) => return Some(frame(centered(t.git_binary.to_owned(), g.muted))),
            Ok(Diff::TooBig) => return Some(frame(centered(t.git_too_big.to_owned(), g.muted))),
            Err(e) => return Some(frame(centered(e.clone(), danger()))),
        };
        let theme = &look.theme;
        let root = repo.root.clone();

        // Its path, what was added and removed, and ↑ ↓ from one change to the next.
        let nav = |id: &'static str, glyph: &'static str, tip: &'static str| {
            div().id(id).group(id).size(px(28.)).rounded(px(8.)).flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(g.hover)).tooltip(tooltip(tip)).child(icon(glyph, 15., g.muted).group_hover(id, |s| s.text_color(g.text)))
        };
        let (rp, rn) = (root.clone(), root.clone());
        let jump = move |this: &mut Shell, root: &Path, forward: bool, cx: &mut Context<Shell>| {
            let Some(repo) = this.repo_mut(root) else { return };
            let Some((_, d)) = &repo.diff else { return };
            let Ok(Diff::Rows { hunks, .. }) = &**d else { return };
            if hunks.is_empty() {
                return;
            }
            let n = hunks.len();
            repo.hunk = if forward { (repo.hunk + 1) % n } else { (repo.hunk + n - 1) % n };
            repo.scroll.scroll_to_item_strict(hunks[repo.hunk].saturating_sub(3), ScrollStrategy::Top);
            cx.notify();
        };
        let jump2 = jump.clone();
        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .h(px(44.))
            .flex_none()
            .border_b_1()
            .border_color(g.edge)
            .child(icon("git-branch", 16., g.accent))
            .child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).child(path.clone()))
            .children(status.map(|s| div().flex_none().text_size(px(12.)).text_color(hsla(s.color(theme))).child(s.label(t))))
            .child(div().flex_none().font_family(crate::ui::pane::mono_font()).text_size(px(12.)).text_color(hsla(theme.ansi[2])).child(format!("+{added}")))
            .child(div().flex_none().font_family(crate::ui::pane::mono_font()).text_size(px(12.)).text_color(hsla(theme.ansi[1])).child(format!("−{removed}")))
            .child(div().flex_1())
            .when(!hunks.is_empty(), |d| {
                d.child(nav("diff-prev", "arrow-up", t.git_prev_change).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| jump(this, &rp, false, cx))))
                    .child(nav("diff-next", "arrow-down", t.git_next_change).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| jump2(this, &rn, true, cx))))
            })
            .child(nav("diff-close", "x", t.close).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.close_diff(window, cx))));

        // The two versions, side by side.
        let split = repo.split;
        let code_bounds = repo.code.get();
        let char_w = DIFF_FONT * 0.6;
        let text_w = widest as f32 * char_w + 24.;
        let side_w = (f32::from(code_bounds.size.width) * split.min(1. - split) - GUTTER).max(1.);
        let max_h = (text_w - side_w).max(0.);
        let hscroll = repo.hscroll.clamp(0., max_h);
        let pal = Palette {
            text: g.text,
            muted: with_alpha_hsla(g.muted, 0.8),
            red: hsla(theme.ansi[1]),
            green: hsla(theme.ansi[2]),
            blank: gpui::hsla(0., 0., 0., if g.dark { 0.18 } else { 0.06 }),
            edge: g.edge,
            kinds: [Kind::Text, Kind::Comment, Kind::Str, Kind::Number, Kind::Keyword, Kind::Key, Kind::Tag].map(|k| {
                hsla(match k {
                    Kind::Text => theme.text,
                    Kind::Comment => theme.text_muted,
                    Kind::Str => theme.ansi[2],
                    Kind::Number => theme.ansi[3],
                    Kind::Keyword => theme.ansi[5],
                    Kind::Key => theme.ansi[4],
                    Kind::Tag => theme.ansi[6],
                })
            }),
        };
        let lang = Syntax::detect(path.rsplit('/').next().unwrap_or(&path));
        let rows_diff = diff.clone();
        let pal2 = pal.clone();
        let list = uniform_list("git-diff-rows", rows_len, move |range, _, _| {
            let Ok(Diff::Rows { rows, .. }) = &*rows_diff else { return Vec::new() };
            range.map(|i| diff_row(&rows[i], split, hscroll, lang, &pal2)).collect::<Vec<_>>()
        })
        .size_full()
        .track_scroll(repo.scroll.clone())
        .on_scroll_wheel(cx.listener(move |this, ev: &ScrollWheelEvent, _, cx| {
            let dx = f32::from(ev.delta.pixel_delta(px(DIFF_ROW_H)).x);
            if dx != 0. {
                if let Some(repo) = this.tabs.get_mut(this.active).and_then(|t| t.git.as_mut()).and_then(GitSide::shown_mut) {
                    repo.hscroll = (repo.hscroll - dx).clamp(0., max_h);
                }
                cx.notify();
            }
        }));
        let code_cell = repo.code.clone();
        let code = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .font_family(crate::ui::pane::mono_font())
            .text_size(px(DIFF_FONT))
            .line_height(px(DIFF_ROW_H))
            .child(canvas(move |b, _, _| code_cell.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(list)
            // Where the versions meet: dragged to give one more room.
            .child(
                div()
                    .id("diff-split")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(split))
                    .ml(px(-3.))
                    .w(px(6.))
                    .cursor_col_resize()
                    .hover(|s| s.bg(with_alpha_hsla(g.accent, 0.5)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                            this.git_drag = Some(GitDrag::Split);
                            cx.stop_propagation();
                        }),
                    ),
            );

        // A sideways bar under each version, moving both.
        let bar = |id: &'static str, share: f32| {
            let track_w = (f32::from(code_bounds.size.width) * share - GUTTER - 8.).max(0.);
            let thumb_w = if text_w > 0. { (track_w * side_w / text_w).clamp(24., track_w.max(24.)) } else { track_w };
            let travel = (track_w - thumb_w).max(1.);
            let per_px = max_h / travel;
            div().h_full().pl(px(GUTTER)).pr(px(8.)).when(share == split, |d| d.w(relative(split))).when(share != split, |d| d.flex_1()).child(
                div().relative().size_full().when(max_h > 0., |d| {
                    d.child(
                        div()
                            .id(id)
                            .absolute()
                            .top(px(2.))
                            .bottom(px(2.))
                            .left(px(travel * hscroll / max_h.max(1.)))
                            .w(px(thumb_w))
                            .rounded(px(4.))
                            .bg(with_alpha_hsla(g.muted, 0.3))
                            .hover(|s| s.bg(with_alpha_hsla(g.muted, 0.55)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                    let from = this.tabs.get(this.active).and_then(|t| t.git.as_ref()).and_then(GitSide::shown).map_or(0., |r| r.hscroll);
                                    this.git_drag = Some(GitDrag::Bar { x: f32::from(ev.position.x), from, per_px });
                                    cx.stop_propagation();
                                }),
                            ),
                    )
                }),
            )
        };
        let bars = div().flex().h(px(BAR_H)).flex_none().child(bar("diff-bar-left", split)).child(bar("diff-bar-right", 1. - split));

        // The whole file in miniature, the part in sight framed: a click or a drag goes there.
        let map_cell = repo.map.clone();
        let map_diff = diff.clone();
        let scroll = repo.scroll.clone();
        let view_cell = repo.code.clone();
        let map_pal = pal.clone();
        let sight = with_alpha_hsla(g.text, 0.08);
        let sight_edge = with_alpha_hsla(g.text, 0.18);
        let map = div()
            .id("diff-map")
            .w(px(MAP_W))
            .h_full()
            .flex_none()
            .border_l_1()
            .border_color(g.edge)
            .bg(gpui::hsla(0., 0., 0., if g.dark { 0.14 } else { 0.05 }))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    this.git_drag = Some(GitDrag::Map);
                    this.map_to(f32::from(ev.position.y), cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                canvas(
                    move |b, _, _| map_cell.set(b),
                    move |b, _, window, _| {
                        let Ok(Diff::Rows { rows, .. }) = &*map_diff else { return };
                        paint_map(window, b, rows, &map_pal);
                        // The part in sight.
                        let state = scroll.0.borrow();
                        let handle = &state.base_handle;
                        let total = rows.len() as f32 * DIFF_ROW_H;
                        if total <= 0. {
                            return;
                        }
                        let visible = f32::from(view_cell.get().size.height).min(total);
                        let offset = -f32::from(handle.offset().y);
                        let inner_h = f32::from(b.size.height) - 8.;
                        let used = inner_h.min(rows.len() as f32 * 3.);
                        let y = f32::from(b.origin.y) + 4. + offset / total * used;
                        let h = (visible / total * used).max(6.);
                        let frame = Bounds::new(point(b.origin.x + px(1.), px(y)), gpui::size(b.size.width - px(2.), px(h)));
                        window.paint_quad(gpui::quad(frame, px(2.), sight, px(1.), sight_edge, gpui::BorderStyle::Solid));
                    },
                )
                .size_full(),
            );

        let titles = div()
            .flex()
            .h(px(24.))
            .flex_none()
            .text_size(px(11.5))
            .text_color(g.muted)
            .child(div().w(relative(split)).pl(px(12.)).flex().items_center().child(labels.0))
            .child(div().flex_1().pl(px(12.)).flex().items_center().child(labels.1))
            .child(div().w(px(MAP_W)).flex_none());
        let body = div().flex().flex_1().min_h_0().child(div().flex().flex_col().flex_1().min_w_0().child(div().flex_1().min_h_0().flex().child(code)).child(bars)).child(map);
        let _ = &pal.edge;
        Some(frame(div().size_full().flex().flex_col().child(header).child(titles).child(body).into_any_element()))
    }

    /// For the debug hook: the first file changed, compared.
    pub(super) fn debug_pick_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.active_git().and_then(GitSide::shown_mut) else { return };
        let Some(change) = repo.files.iter().find(|f| f.status == Status::Modified).or(repo.files.first()).cloned() else { return };
        let root = repo.root.clone();
        let job = repo.pick_change(change);
        self.git_jobs(&root, job, cx);
        self.show_diff(window, cx);
    }

    /// For the debug hook: a tab of the panel (the history: its last commit opened).
    pub(super) fn debug_git_mode(&mut self, hook: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mode = match hook {
            "gitlog" => Mode::History,
            "gitpulls" => Mode::Pulls,
            _ => Mode::Issues,
        };
        let Some(repo) = self.active_git().and_then(GitSide::shown_mut) else { return };
        let root = repo.root.clone();
        let jobs = repo.switch_mode(mode);
        self.git_jobs(&root, jobs, cx);
        if mode == Mode::Issues {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(3000)).await;
                let _ = this.update_in(cx, |this, window, cx| this.debug_pick_issue(&root, window, cx));
            })
            .detach();
        } else if mode == Mode::History {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(1500)).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    let Some(repo) = this.active_git().and_then(GitSide::shown_mut) else { return };
                    let Some(commit) = repo.commits.first().cloned() else { return };
                    let root = repo.root.clone();
                    let job = repo.open_commit(commit);
                    this.git_jobs(&root, Some(job), cx);
                    this.show_diff(window, cx);
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// The map clicked or dragged at `y`: the comparison scrolled there.
    fn map_to(&mut self, y: f32, cx: &mut Context<Self>) {
        let Some(repo) = self.tabs.get_mut(self.active).and_then(|t| t.git.as_mut()).and_then(GitSide::shown_mut) else { return };
        let Some((_, d)) = &repo.diff else { return };
        let Ok(Diff::Rows { rows, .. }) = &**d else { return };
        let b = repo.map.get();
        let n = rows.len();
        let used = (f32::from(b.size.height) - 8.).min(n as f32 * 3.).max(1.);
        let total = n as f32 * DIFF_ROW_H;
        let state = repo.scroll.0.borrow();
        let visible = f32::from(repo.code.get().size.height).min(total);
        let fraction = ((y - f32::from(b.origin.y) - 4.) / used).clamp(0., 1.);
        let offset = (fraction * total - visible / 2.).clamp(0., (total - visible).max(0.));
        state.base_handle.set_offset(point(px(0.), px(-offset)));
        cx.notify();
    }

    /// The pointer during a drag in the comparison.
    pub(super) fn git_drag_cursor(&self) -> Option<gpui::CursorStyle> {
        self.git_drag.map(|drag| match drag {
            GitDrag::Split => gpui::CursorStyle::ResizeColumn,
            GitDrag::Map => gpui::CursorStyle::PointingHand,
            GitDrag::Bar { .. } => gpui::CursorStyle::Arrow,
        })
    }

    /// A drag in the comparison (where the versions meet, the map, a sideways bar).
    pub(super) fn git_drag_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.git_drag else { return false };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.git_drag = None;
            return false;
        }
        match drag {
            GitDrag::Map => self.map_to(f32::from(ev.position.y), cx),
            GitDrag::Split | GitDrag::Bar { .. } => {
                let Some(repo) = self.tabs.get_mut(self.active).and_then(|t| t.git.as_mut()).and_then(GitSide::shown_mut) else { return true };
                match drag {
                    GitDrag::Split => {
                        let b = repo.code.get();
                        let w = f32::from(b.size.width).max(1.);
                        repo.split = ((f32::from(ev.position.x) - f32::from(b.origin.x)) / w).clamp(0.1, 0.9);
                    }
                    GitDrag::Bar { x, from, per_px } => repo.hscroll = (from + (f32::from(ev.position.x) - x) * per_px).max(0.),
                    GitDrag::Map => {}
                }
                cx.notify();
            }
        }
        true
    }
}

/// A line of the comparison: the old line on the left, the new one on the right.
fn diff_row(row: &Row, split: f32, hscroll: f32, lang: &'static Syntax, pal: &Palette) -> AnyElement {
    let (left_tint, right_tint) = match row.kind {
        RowKind::Same => (None, None),
        RowKind::Removed => (Some(pal.red), None),
        RowKind::Added => (None, Some(pal.green)),
        RowKind::Changed => (Some(pal.red), Some(pal.green)),
    };
    let side = |line: &Option<(usize, String)>, tint: Option<Hsla>| {
        let base = div().h(px(DIFF_ROW_H)).flex().overflow_hidden().relative();
        match line {
            Some((number, text)) => {
                let highlights: Vec<(Range<usize>, HighlightStyle)> = codetext::spans(text, lang)
                    .into_iter()
                    .filter(|(r, k)| *k != Kind::Text && !r.is_empty())
                    .map(|(r, k)| (r, HighlightStyle { color: Some(pal.kinds[kind_index(k)]), ..Default::default() }))
                    .collect();
                let shown = if text.is_empty() { " ".to_owned() } else { text.clone() };
                base.when_some(tint, |d, c| d.bg(with_alpha_hsla(c, 0.14)).child(div().absolute().left_0().top_0().bottom_0().w(px(3.)).bg(with_alpha_hsla(c, 0.8))))
                    .child(div().flex_none().w(px(GUTTER)).pr(px(8.)).flex().justify_end().text_color(pal.muted).child(number.to_string()))
                    .child(div().flex_1().min_w_0().overflow_hidden().child(div().flex_none().ml(px(-hscroll)).whitespace_nowrap().text_color(pal.text).child(if text.is_empty() { StyledText::new(shown) } else { StyledText::new(shown).with_highlights(highlights) })))
            }
            // The other side has lines here: this one none.
            None => base.bg(pal.blank),
        }
    };
    div()
        .flex()
        .w_full()
        .h(px(DIFF_ROW_H))
        .child(side(&row.left, left_tint).w(relative(split)))
        .child(div().w(px(1.)).h_full().bg(pal.edge))
        .child(side(&row.right, right_tint).flex_1())
        .into_any_element()
}

/// The whole file in miniature, VS Code style: its lines as strokes, the changes in red and green.
fn paint_map(window: &mut Window, b: Bounds<Pixels>, rows: &[Row], pal: &Palette) {
    let n = rows.len();
    if n == 0 {
        return;
    }
    let (x0, y0) = (f32::from(b.origin.x) + 4., f32::from(b.origin.y) + 4.);
    let (w, h) = (f32::from(b.size.width) - 8., f32::from(b.size.height) - 8.);
    // Up to 3 px a line; a long file: several lines a pixel.
    let used = h.min(n as f32 * 3.);
    let buckets = n.min(h.max(1.) as usize).max(1);
    let bucket_h = used / buckets as f32;
    let half = (w - 2.) / 2.;
    let stroke = with_alpha_hsla(pal.muted, 0.45);
    let rect = |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(px(x), px(y)), gpui::size(px(w), px(h)));
    for bucket in 0..buckets {
        let (from, to) = (bucket * n / buckets, ((bucket + 1) * n / buckets).max(bucket * n / buckets + 1));
        let y = y0 + bucket as f32 * bucket_h;
        for (k, tint) in [(0usize, pal.red), (1, pal.green)] {
            let x = x0 + k as f32 * (half + 2.);
            let mut changed = false;
            let (mut indent, mut len) = (usize::MAX, 0usize);
            for row in &rows[from..to.min(n)] {
                let line = if k == 0 { &row.left } else { &row.right };
                changed |= match row.kind {
                    RowKind::Same => false,
                    RowKind::Removed => k == 0,
                    RowKind::Added => k == 1,
                    RowKind::Changed => true,
                } && line.is_some();
                if let Some((_, text)) = line {
                    let trimmed = text.trim_start();
                    if !trimmed.is_empty() {
                        indent = indent.min(text.len() - trimmed.len());
                        len = len.max(text.chars().count());
                    }
                }
            }
            if changed {
                window.paint_quad(gpui::fill(rect(x, y, half, bucket_h.max(1.)), with_alpha_hsla(tint, 0.55)));
            }
            if len > 0 {
                let scale = half / 100.;
                let start = (indent.min(100) as f32 * scale).min(half);
                let end = (len.min(100) as f32 * scale).max(start + 1.);
                let lh = (bucket_h * 0.6).max(1.);
                window.paint_quad(gpui::fill(rect(x + start, y + (bucket_h - lh) / 2., end - start, lh), if changed { tint } else { stroke }));
            }
        }
    }
}

/// Branches matching what is typed: local ones, then remote ones not followed by a local one.
fn filter_branches<'a>(branches: &'a Branches, typed: &str) -> (Vec<&'a (String, String)>, Vec<&'a String>) {
    let needle = typed.trim().to_lowercase();
    let matches = |b: &str| b.to_lowercase().contains(&needle);
    let local = branches.local.iter().filter(|(b, _)| matches(b)).collect();
    // A remote branch already followed by a local one: the local one is enough.
    let followed = |r: &String| branches.local.iter().any(|(_, up)| up == r);
    let remote = branches.remote.iter().filter(|r| !followed(r) && matches(r)).collect();
    (local, remote)
}

/// "origin/feature": "feature" if it exists already, else a new one following it.
fn pick_remote(branches: &Branches, r: &str) -> Op {
    let short = r.split_once('/').map_or(r, |(_, b)| b);
    if branches.local.iter().any(|(b, _)| b == short) { Op::Switch(short.to_owned()) } else { Op::Track(r.to_owned()) }
}

/// A new branch; "-x" would be read as an option.
fn create_op(name: &str) -> Result<Op, ()> {
    if name.starts_with('-') || name.contains(char::is_whitespace) { Err(()) } else { Ok(Op::Create(name.to_owned())) }
}

fn small_icon(g: &Glass, id: impl Into<gpui::ElementId>, glyph: &'static str) -> gpui::Stateful<gpui::Div> {
    let id = id.into();
    let group = gpui::SharedString::from(format!("{id:?}"));
    div()
        .id(id)
        .group(group.clone())
        .flex_none()
        .size(px(24.))
        .rounded(px(7.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(g.hover))
        .child(icon(glyph, 14., g.muted).group_hover(group, |s| s.text_color(g.text)))
}

fn count_badge(g: &Glass, n: usize) -> gpui::Div {
    div().flex_none().min_w(px(18.)).h(px(17.)).px(px(5.)).rounded_full().bg(g.accent).flex().items_center().justify_center().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(g.on_accent).child(n.to_string())
}

/// The branch checked out, and how far it is from the server.
fn branch_label(head: &Head, look: &Look, t: &crate::i18n::Strings, size: f32) -> gpui::Div {
    let theme = &look.theme;
    let detached = head.branch.is_empty();
    let branch = if detached { t.git_detached.to_owned() } else { head.branch.clone() };
    div()
        .flex()
        .gap(px(4.))
        .whitespace_nowrap()
        .font_family(crate::ui::pane::mono_font())
        .text_size(px(size))
        .child(div().text_color(if detached { hsla(theme.ansi[3]) } else { look.glass.accent }).child(branch))
        .when(head.ahead > 0, |d| d.child(div().text_color(hsla(theme.ansi[2])).child(format!("↑{}", head.ahead))))
        .when(head.behind > 0, |d| d.child(div().text_color(hsla(theme.ansi[3])).child(format!("↓{}", head.behind))))
}

/// A file in a list: its icon, name, folder and status letter.
pub(super) fn file_row(id: impl Into<gpui::ElementId>, change: &FileChange, selected: bool, look: &Look, t: &crate::i18n::Strings) -> gpui::Stateful<gpui::Div> {
    let g = &look.glass;
    let (dir, name) = match change.path.rsplit_once('/') {
        Some((d, n)) => (d, n),
        None => ("", change.path.as_str()),
    };
    let color = hsla(change.status.color(&look.theme));
    let mut tip = format!("{}\n{}", change.path, change.status.label(t));
    if let Some(old) = &change.old_path {
        tip.push_str(&format!(" ({old} → {})", change.path));
    }
    div()
        .id(id.into())
        .h(px(FILE_ROW_H))
        .flex()
        .items_center()
        .gap(px(7.))
        .px(px(6.))
        .rounded(px(8.))
        .cursor_pointer()
        .when(selected, |d| d.bg(g.picked))
        .when(!selected, |d| d.hover(|s| s.bg(g.hover)))
        .tooltip(tooltip(tip))
        .child(icon(super::tree::glyph(name, false, false), 14., super::tree::glyph_color(g, false)))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(6.))
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .child(div().flex_none().text_size(px(13.)).text_color(if selected { g.text } else { with_alpha_hsla(g.text, 0.9) }).when(change.status == Status::Deleted, |d| d.line_through()).child(name.to_owned()))
                .when(!dir.is_empty(), |d| d.child(div().min_w_0().overflow_hidden().text_ellipsis().text_size(px(11.5)).text_color(g.muted).child(dir.to_owned()))),
        )
        .child(div().flex_none().w(px(14.)).flex().justify_center().font_family(crate::ui::pane::mono_font()).text_size(px(12.)).text_color(color).child(change.status.letter()))
}

/// A commit in the history: a dot on the line of commits, its branches and tags, its subject; below,
/// its hash, author and age.
fn commit_row(i: usize, c: &Commit, look: &Look, t: &crate::i18n::Strings) -> gpui::Stateful<gpui::Div> {
    let g = &look.glass;
    let theme = &look.theme;
    let head = c.refs.iter().any(|r| matches!(r, Ref::Head(_)));
    let dot = if head {
        div().size(px(9.)).rounded_full().bg(g.accent)
    } else if c.merge {
        div().size(px(8.)).rounded_full().border_2().border_color(g.muted)
    } else {
        div().size(px(7.)).rounded_full().bg(g.muted)
    };
    let refs = c.refs.iter().take(3).map(|r| {
        let (text, color) = match r {
            Ref::Head(b) => (b, g.accent),
            Ref::Branch(b) => (b, hsla(theme.ansi[4])),
            Ref::Tag(tag) => (tag, hsla(theme.ansi[3])),
        };
        div()
            .flex_none()
            .max_w(px(110.))
            .px(px(5.))
            .rounded(px(4.))
            .bg(with_alpha_hsla(color, 0.16))
            .when(matches!(r, Ref::Head(_)), |d| d.border_1().border_color(with_alpha_hsla(color, 0.6)))
            .text_size(px(11.))
            .text_color(color)
            .whitespace_nowrap()
            .overflow_hidden()
            .text_ellipsis()
            .child(text.clone())
    });
    let tip = format!("{}\n\n{}\n{} <{}>\n{}", c.subject, c.hash, c.author, c.email, date(c.time, "%Y-%m-%d %H:%M"));
    div()
        .id(("git-commit-row", i))
        .h(px(COMMIT_ROW_H))
        .flex()
        .gap(px(8.))
        .px(px(4.))
        .rounded(px(8.))
        .cursor_pointer()
        .hover(|s| s.bg(g.hover))
        .tooltip(tooltip(tip))
        // The line of commits, with the dot.
        .child(div().relative().w(px(14.)).h_full().flex_none().flex().justify_center().child(div().absolute().top_0().bottom_0().w(px(1.5)).bg(with_alpha_hsla(g.muted, 0.3))).child(div().mt(px(11.)).child(dot)))
        .child(
            div()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(3.))
                .flex_1()
                .min_w_0()
                .child(div().flex().items_center().gap(px(5.)).min_w_0().children(refs).child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().text_size(px(13.)).child(c.subject.clone())))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .min_w_0()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_size(px(11.5))
                        .child(div().flex_none().font_family(crate::ui::pane::mono_font()).text_color(with_alpha_hsla(g.accent, 0.8)).child(c.short.clone()))
                        .child(div().min_w_0().overflow_hidden().text_ellipsis().text_color(g.muted).child(format!("{}  ·  {}", c.author, ago(c.time, t)))),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn branches() -> Branches {
        Branches { local: vec![("main".into(), "origin/main".into()), ("feature".into(), String::new())], remote: vec!["origin/main".into(), "origin/other".into(), "origin/feature".into()] }
    }

    #[test]
    fn filters_branches() {
        let b = branches();
        let (local, remote) = filter_branches(&b, "");
        assert_eq!(local.len(), 2);
        // origin/main is followed by main.
        assert_eq!(remote, vec!["origin/other", "origin/feature"]);
        let (local, remote) = filter_branches(&b, "oth");
        assert!(local.is_empty());
        assert_eq!(remote, vec!["origin/other"]);
    }

    #[test]
    fn picks_remote_branches() {
        let b = branches();
        assert_eq!(pick_remote(&b, "origin/feature"), Op::Switch("feature".into()));
        assert_eq!(pick_remote(&b, "origin/other"), Op::Track("origin/other".into()));
        assert!(create_op("-x").is_err());
        assert!(create_op("a b").is_err());
        assert_eq!(create_op("new"), Ok(Op::Create("new".into())));
    }
}
