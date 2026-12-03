//! The pull requests (GitHub) or merge requests (GitLab) of a repository, through `gh` or `glab` as the
//! issues: the list, one with its checks, reviews and comments, the files it changes (its commits
//! fetched, nothing else changes in the folder), and what changes it. Shown by app/pulls.rs (egui) and
//! ui/shell/forge.rs (GPUI).

use std::path::Path;

use ecolor::Color32;
use serde::Deserialize;

use super::issues::{Author, Forge, GlLabel, GlUser, Label, explain, forge, gh, gl_author, gl_labels, glab, login, timestamp};
use crate::gitcore::FileChange;
use crate::i18n::Strings;
use crate::theme::Theme;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Open,
    Draft,
    Merged,
    Closed,
}

impl State {
    /// GitHub's "OPEN" / "MERGED" / "CLOSED" (and its draft flag), GitLab's "opened" / "merged" / "closed"
    /// / "locked".
    pub fn of(state: &str, draft: bool) -> Self {
        match state.to_ascii_lowercase().as_str() {
            "merged" => Self::Merged,
            "open" | "opened" if draft => Self::Draft,
            "open" | "opened" => Self::Open,
            _ => Self::Closed,
        }
    }

    pub fn color(self, theme: &Theme) -> Color32 {
        match self {
            Self::Open => theme.ansi[2],
            Self::Draft => theme.text_muted,
            Self::Merged => theme.ansi[5],
            Self::Closed => theme.ansi[1],
        }
    }

    pub fn label(self, t: &Strings) -> &'static str {
        match self {
            Self::Open => t.pulls_state_open,
            Self::Draft => t.pulls_state_draft,
            Self::Merged => t.pulls_state_merged,
            Self::Closed => t.pulls_state_closed,
        }
    }

    pub fn open(self) -> bool {
        matches!(self, Self::Open | Self::Draft)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Pull {
    pub number: u64,
    pub title: String,
    pub state: State,
    pub author: Option<Author>,
    pub labels: Vec<Label>,
    pub created_at: String,
    pub head: String,
    pub base: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Check {
    Pending,
    Passed,
    Failed,
    Skipped,
}

/// A check run on the last commit: its name, how it went, where to see it.
#[derive(Clone, PartialEq, Debug)]
pub struct CheckRun {
    pub name: String,
    pub state: Check,
    pub url: String,
}

/// The description, a comment or a review, in order.
#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub author: String,
    pub at: String,
    pub body: String,
    /// A review: what it said ("APPROVED", "CHANGES_REQUESTED", "COMMENTED").
    pub review: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Detail {
    pub number: u64,
    pub title: String,
    pub state: State,
    pub author: Option<Author>,
    pub labels: Vec<Label>,
    pub created_at: String,
    pub body: String,
    pub url: String,
    pub head: String,
    pub base: String,
    /// The last commit of the branch, and the one of the base it is compared with (empty: unknown).
    pub head_oid: String,
    pub base_oid: String,
    /// Lines added and removed (GitHub only).
    pub added: u64,
    pub removed: u64,
    /// "APPROVED", "CHANGES_REQUESTED", "REVIEW_REQUIRED" (GitHub), or empty.
    pub decision: String,
    /// Can't be merged as it is.
    pub conflicts: bool,
    pub checks: Vec<CheckRun>,
    pub entries: Vec<Entry>,
}

// What gh gives.

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GhPull {
    pub number: u64,
    pub title: String,
    pub state: String,
    #[serde(default)]
    pub is_draft: bool,
    #[serde(default)]
    pub author: Option<Author>,
    #[serde(default)]
    pub labels: Vec<Label>,
    pub created_at: String,
    #[serde(default)]
    pub head_ref_name: String,
    #[serde(default)]
    pub base_ref_name: String,
}

impl From<GhPull> for Pull {
    fn from(p: GhPull) -> Self {
        Pull { number: p.number, title: p.title, state: State::of(&p.state, p.is_draft), author: p.author, labels: p.labels, created_at: p.created_at, head: p.head_ref_name, base: p.base_ref_name }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GhComment {
    #[serde(default)]
    pub author: Option<Author>,
    #[serde(default)]
    pub body: String,
    pub created_at: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GhReview {
    #[serde(default)]
    pub author: Option<Author>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub submitted_at: Option<String>,
    #[serde(default)]
    pub state: String,
}

/// A check run (GitHub Actions...) or an older commit status: one or the other's fields.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GhCheck {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub conclusion: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub details_url: String,
    #[serde(default)]
    pub target_url: String,
}

impl From<GhCheck> for CheckRun {
    fn from(c: GhCheck) -> Self {
        let state = match (c.status.as_str(), c.conclusion.as_str(), c.state.as_str()) {
            (_, "SUCCESS", _) | (_, _, "SUCCESS") => Check::Passed,
            (_, "FAILURE" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE", _) | (_, _, "FAILURE" | "ERROR") => Check::Failed,
            (_, "SKIPPED" | "NEUTRAL" | "STALE", _) => Check::Skipped,
            _ => Check::Pending,
        };
        let name = if c.name.is_empty() { c.context } else { c.name };
        CheckRun { name, state, url: if c.details_url.is_empty() { c.target_url } else { c.details_url } }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GhDetail {
    pub number: u64,
    pub title: String,
    pub state: String,
    #[serde(default)]
    pub is_draft: bool,
    #[serde(default)]
    pub author: Option<Author>,
    #[serde(default)]
    pub labels: Vec<Label>,
    pub created_at: String,
    #[serde(default)]
    pub body: String,
    pub url: String,
    #[serde(default)]
    pub head_ref_name: String,
    #[serde(default)]
    pub base_ref_name: String,
    #[serde(default)]
    pub head_ref_oid: String,
    #[serde(default)]
    pub base_ref_oid: String,
    #[serde(default)]
    pub additions: u64,
    #[serde(default)]
    pub deletions: u64,
    #[serde(default)]
    pub review_decision: Option<String>,
    #[serde(default)]
    pub mergeable: String,
    #[serde(default)]
    pub status_check_rollup: Vec<GhCheck>,
    #[serde(default)]
    pub comments: Vec<GhComment>,
    #[serde(default)]
    pub reviews: Vec<GhReview>,
}

impl From<GhDetail> for Detail {
    fn from(d: GhDetail) -> Self {
        let mut entries: Vec<Entry> = d.comments.into_iter().map(|c| Entry { author: login(&c.author).to_owned(), at: c.created_at, body: c.body, review: None }).collect();
        // A review with nothing to say but comments on lines: those are on GitHub.
        entries.extend(d.reviews.into_iter().filter(|r| r.state != "COMMENTED" || !r.body.trim().is_empty()).filter(|r| r.state != "PENDING").map(|r| Entry {
            author: login(&r.author).to_owned(),
            at: r.submitted_at.unwrap_or_default(),
            body: r.body,
            review: Some(r.state),
        }));
        entries.sort_by_key(|e| timestamp(&e.at));
        Detail {
            number: d.number,
            title: d.title,
            state: State::of(&d.state, d.is_draft),
            author: d.author,
            labels: d.labels,
            created_at: d.created_at,
            body: d.body,
            url: d.url,
            head: d.head_ref_name,
            base: d.base_ref_name,
            head_oid: d.head_ref_oid,
            base_oid: d.base_ref_oid,
            added: d.additions,
            removed: d.deletions,
            decision: d.review_decision.unwrap_or_default(),
            conflicts: d.mergeable == "CONFLICTING",
            checks: d.status_check_rollup.into_iter().map(CheckRun::from).collect(),
            entries,
        }
    }
}

// What GitLab's API gives.

#[derive(Deserialize)]
pub struct GlMr {
    pub iid: u64,
    pub title: String,
    pub state: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub author: Option<GlUser>,
    #[serde(default)]
    pub labels: Vec<GlLabel>,
    pub created_at: String,
    #[serde(default)]
    pub source_branch: String,
    #[serde(default)]
    pub target_branch: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub web_url: String,
    #[serde(default)]
    pub diff_refs: Option<GlRefs>,
    #[serde(default)]
    pub head_pipeline: Option<GlPipeline>,
    #[serde(default)]
    pub has_conflicts: bool,
}

#[derive(Deserialize)]
pub struct GlRefs {
    #[serde(default)]
    pub base_sha: Option<String>,
    #[serde(default)]
    pub head_sha: Option<String>,
}

#[derive(Deserialize)]
pub struct GlPipeline {
    pub status: String,
    #[serde(default)]
    pub web_url: String,
}

#[derive(Deserialize)]
pub struct GlNote {
    #[serde(default)]
    pub author: Option<GlUser>,
    pub body: String,
    pub created_at: String,
    #[serde(default)]
    pub system: bool,
}

impl From<GlMr> for Pull {
    fn from(m: GlMr) -> Self {
        Pull { number: m.iid, title: m.title, state: State::of(&m.state, m.draft), author: gl_author(m.author), labels: gl_labels(m.labels), created_at: m.created_at, head: m.source_branch, base: m.target_branch }
    }
}

pub fn gl_check(p: GlPipeline) -> CheckRun {
    let state = match p.status.as_str() {
        "success" => Check::Passed,
        "failed" | "canceled" => Check::Failed,
        "skipped" | "manual" => Check::Skipped,
        _ => Check::Pending,
    };
    CheckRun { name: "Pipeline".into(), state, url: p.web_url }
}

pub fn read_list(root: &Path, t: &Strings) -> Result<Vec<Pull>, String> {
    match forge(root) {
        None => Err(t.issues_not_github.to_owned()),
        Some(Forge::GitHub) => {
            let out = explain(gh(root, &["pr", "list", "--state", "all", "--limit", "300", "--json", "number,title,state,isDraft,author,labels,createdAt,headRefName,baseRefName"], None), t)?;
            let pulls: Vec<GhPull> = serde_json::from_slice(&out).map_err(|e| e.to_string())?;
            Ok(pulls.into_iter().map(Pull::from).collect())
        }
        Some(Forge::GitLab(host)) => {
            let mut pulls = Vec::new();
            for page in 1..=3 {
                let endpoint = format!("projects/:id/merge_requests?state=all&per_page=100&page={page}&with_labels_details=true");
                let out = glab(root, &host, "GET", &endpoint, &[], None, t)?;
                let batch: Vec<GlMr> = serde_json::from_slice(&out).map_err(|e| e.to_string())?;
                let full = batch.len() == 100;
                pulls.extend(batch.into_iter().map(Pull::from));
                if !full {
                    break;
                }
            }
            Ok(pulls)
        }
    }
}

pub fn read_detail(root: &Path, number: u64, t: &Strings) -> Result<Detail, String> {
    let n = number.to_string();
    match forge(root) {
        None => Err(t.issues_not_github.to_owned()),
        Some(Forge::GitHub) => {
            let fields = "number,title,state,isDraft,author,labels,createdAt,body,url,headRefName,baseRefName,headRefOid,baseRefOid,additions,deletions,reviewDecision,mergeable,statusCheckRollup,comments,reviews";
            let out = explain(gh(root, &["pr", "view", &n, "--json", fields], None), t)?;
            serde_json::from_slice::<GhDetail>(&out).map(Detail::from).map_err(|e| e.to_string())
        }
        Some(Forge::GitLab(host)) => {
            let out = glab(root, &host, "GET", &format!("projects/:id/merge_requests/{n}?with_labels_details=true"), &[], None, t)?;
            let m: GlMr = serde_json::from_slice(&out).map_err(|e| e.to_string())?;
            let out = glab(root, &host, "GET", &format!("projects/:id/merge_requests/{n}/notes?sort=asc&order_by=created_at&per_page=100"), &[], None, t)?;
            let notes: Vec<GlNote> = serde_json::from_slice(&out).map_err(|e| e.to_string())?;
            let entries = notes.into_iter().filter(|n| !n.system).map(|n| Entry { author: gl_author(n.author).map(|a| a.login).unwrap_or_else(|| "ghost".into()), at: n.created_at, body: n.body, review: None }).collect();
            let (base_oid, head_oid) = m.diff_refs.as_ref().map(|r| (r.base_sha.clone().unwrap_or_default(), r.head_sha.clone().unwrap_or_default())).unwrap_or_default();
            Ok(Detail {
                number: m.iid,
                title: m.title,
                state: State::of(&m.state, m.draft),
                author: gl_author(m.author),
                labels: gl_labels(m.labels),
                created_at: m.created_at,
                body: m.description.unwrap_or_default(),
                url: m.web_url,
                head: m.source_branch,
                base: m.target_branch,
                head_oid,
                base_oid,
                added: 0,
                removed: 0,
                decision: String::new(),
                conflicts: m.has_conflicts,
                checks: m.head_pipeline.map(gl_check).into_iter().collect(),
                entries,
            })
        }
    }
}

/// The files a pull request changes, and the two commits they are compared between.
#[derive(Clone, PartialEq, Debug)]
pub struct PrFiles {
    pub head: String,
    pub base: String,
    pub files: Vec<FileChange>,
}

/// The remote the pull request lives on: the one whose address holds its project's path ("owner/repo"
/// in its address on the forge), else "origin".
pub fn remote_for(root: &Path, url: &str) -> String {
    let project = url.split_once("://").map_or(url, |(_, r)| r).split_once('/').map_or("", |(_, r)| r);
    let project = project.split("/pull/").next().unwrap_or("").split("/-/").next().unwrap_or("").to_lowercase();
    let mut cmd = crate::gitcore::git(root);
    cmd.args(["remote", "-v"]);
    let out = crate::gitcore::run(cmd).unwrap_or_default();
    let text = String::from_utf8_lossy(&out);
    let found = text.lines().find_map(|l| {
        let mut words = l.split_whitespace();
        let (name, address) = (words.next()?, words.next()?.to_lowercase());
        (!project.is_empty() && address.trim_end_matches(".git").ends_with(&project)).then(|| name.to_owned())
    });
    found.unwrap_or_else(|| "origin".into())
}

pub fn has_commit(root: &Path, oid: &str) -> bool {
    let mut cmd = crate::gitcore::git(root);
    cmd.args(["cat-file", "-e", &format!("{oid}^{{commit}}")]);
    !oid.is_empty() && crate::gitcore::run(cmd).is_ok()
}

/// Fetches `what` from `remote` (no branch of the folder moves): the commit it points to.
pub fn fetch(root: &Path, remote: &str, what: &str) -> Result<String, String> {
    let mut cmd = crate::gitcore::git(root);
    cmd.args(["fetch", "--no-tags", remote, what]);
    crate::gitcore::run(cmd)?;
    let mut cmd = crate::gitcore::git(root);
    cmd.args(["rev-parse", "FETCH_HEAD"]);
    Ok(String::from_utf8_lossy(&crate::gitcore::run(cmd)?).trim().to_owned())
}

/// The pull request's commits, fetched when not here yet, and what changed from where it left its base.
pub fn read_files(root: &Path, d: &Detail) -> Result<PrFiles, String> {
    let gitlab = d.url.contains("/-/merge_requests/");
    let remote = remote_for(root, &d.url);
    let head = if has_commit(root, &d.head_oid) {
        d.head_oid.clone()
    } else {
        let refspec = if gitlab { format!("refs/merge-requests/{}/head", d.number) } else { format!("refs/pull/{}/head", d.number) };
        fetch(root, &remote, &refspec)?
    };
    let tip = if has_commit(root, &d.base_oid) { d.base_oid.clone() } else { fetch(root, &remote, &d.base)? };
    let mut cmd = crate::gitcore::git(root);
    cmd.args(["merge-base", &tip, &head]);
    let base = crate::gitcore::run(cmd).map(|out| String::from_utf8_lossy(&out).trim().to_owned()).unwrap_or(tip);
    let mut cmd = crate::gitcore::git(root);
    cmd.args(["diff", "--name-status", "-z", "-M", &base, &head]);
    Ok(PrFiles { files: crate::gitcore::parse_name_status(&crate::gitcore::run(cmd)?), head, base })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Method {
    Squash,
    Merge,
    Rebase,
}

/// What changes a pull request.
#[derive(Clone, PartialEq, Debug)]
pub enum Op {
    Comment(u64, String),
    Approve(u64),
    Merge(u64, Method),
    Close(u64),
    Reopen(u64),
    /// Its branch checked out in the folder.
    Checkout(u64),
}

impl Op {
    pub fn number(&self) -> u64 {
        match self {
            Op::Comment(n, _) | Op::Approve(n) | Op::Merge(n, _) | Op::Close(n) | Op::Reopen(n) | Op::Checkout(n) => *n,
        }
    }
}

pub fn run_op(root: &Path, op: &Op, t: &Strings) -> Result<(), String> {
    let n = op.number().to_string();
    match forge(root) {
        None => Err(t.issues_not_github.to_owned()),
        Some(Forge::GitHub) => {
            let result = match op {
                Op::Comment(_, body) => gh(root, &["pr", "comment", &n, "--body-file", "-"], Some(body)),
                Op::Approve(_) => gh(root, &["pr", "review", &n, "--approve"], None),
                Op::Merge(_, method) => {
                    let flag = match method {
                        Method::Squash => "--squash",
                        Method::Merge => "--merge",
                        Method::Rebase => "--rebase",
                    };
                    gh(root, &["pr", "merge", &n, flag], None)
                }
                Op::Close(_) => gh(root, &["pr", "close", &n], None),
                Op::Reopen(_) => gh(root, &["pr", "reopen", &n], None),
                Op::Checkout(_) => gh(root, &["pr", "checkout", &n], None),
            };
            explain(result, t).map(|_| ())
        }
        Some(Forge::GitLab(host)) => {
            let mr = format!("projects/:id/merge_requests/{n}");
            let result = match op {
                Op::Comment(_, body) => glab(root, &host, "POST", &format!("{mr}/notes"), &[("body", "@-")], Some(body), t),
                Op::Approve(_) => glab(root, &host, "POST", &format!("{mr}/approve"), &[], None, t),
                Op::Merge(_, method) => glab(root, &host, "PUT", &format!("{mr}/merge"), &[("squash", if *method == Method::Squash { "true" } else { "false" })], None, t),
                Op::Close(_) => glab(root, &host, "PUT", &mr, &[("state_event", "close")], None, t),
                Op::Reopen(_) => glab(root, &host, "PUT", &mr, &[("state_event", "reopen")], None, t),
                Op::Checkout(_) => match super::issues::cli("glab", root, &["mr", "checkout", &n], None) {
                    None => Err(t.issues_no_glab.replace("{host}", &host)),
                    Some(result) => result,
                },
            };
            result.map(|_| ())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pulls() {
        let out = br#"[{"author":{"login":"jo"},"baseRefName":"main","createdAt":"2026-10-29T08:04:32Z","headRefName":"games","isDraft":false,"labels":[],"number":13,"reviewDecision":"REVIEW_REQUIRED","state":"OPEN","title":"Games"},
            {"author":{"login":"jo"},"baseRefName":"main","createdAt":"2026-10-27T15:30:26Z","headRefName":"runner","isDraft":false,"labels":[],"number":11,"state":"MERGED","title":"Run"},
            {"author":null,"baseRefName":"main","createdAt":"2026-10-20T00:00:00Z","headRefName":"wip","isDraft":true,"labels":[],"number":9,"state":"OPEN","title":"Wip"}]"#;
        let pulls: Vec<Pull> = serde_json::from_slice::<Vec<GhPull>>(out).unwrap().into_iter().map(Pull::from).collect();
        assert_eq!(pulls.iter().map(|p| p.state).collect::<Vec<_>>(), [State::Open, State::Merged, State::Draft]);
        assert_eq!(pulls[0].head, "games");
        assert!(pulls[2].state.open());
    }

    #[test]
    fn reads_a_pull() {
        let out = br#"{"additions":10,"deletions":2,"author":{"login":"jo"},"baseRefName":"main","baseRefOid":"aaa","body":"Text","comments":[{"author":{"login":"bob"},"body":"Later","createdAt":"2026-10-28T10:00:00Z"}],
            "createdAt":"2026-10-28T08:00:00Z","headRefName":"runner","headRefOid":"bbb","isDraft":false,"labels":[],"mergeable":"CONFLICTING","number":11,"reviewDecision":"APPROVED",
            "reviews":[{"author":{"login":"jl"},"body":"","submittedAt":"2026-10-28T09:00:00Z","state":"APPROVED"},{"author":{"login":"jl"},"body":"","submittedAt":"2026-10-28T09:30:00Z","state":"COMMENTED"}],
            "state":"OPEN","statusCheckRollup":[{"__typename":"CheckRun","name":"test","status":"COMPLETED","conclusion":"FAILURE","detailsUrl":"https://x"},{"__typename":"StatusContext","context":"ci","state":"PENDING","targetUrl":"https://y"}],
            "title":"Run","url":"https://github.com/a/b/pull/11"}"#;
        let d = Detail::from(serde_json::from_slice::<GhDetail>(out).unwrap());
        assert!(d.conflicts);
        assert_eq!((d.added, d.removed), (10, 2));
        assert_eq!(d.checks.iter().map(|c| c.state).collect::<Vec<_>>(), [Check::Failed, Check::Pending]);
        assert_eq!(d.checks[1].name, "ci");
        // The approval, then the comment; the empty review left out.
        assert_eq!(d.entries.len(), 2);
        assert_eq!(d.entries[0].review.as_deref(), Some("APPROVED"));
        assert_eq!(d.entries[1].author, "bob");
    }

    #[test]
    fn reads_gitlab_merge_requests() {
        let json = r#"[{"iid":4,"title":"Fix","state":"merged","draft":false,"author":{"username":"jl"},"labels":[],"created_at":"2026-10-01T08:00:00Z","source_branch":"fix","target_branch":"main"},
            {"iid":5,"title":"Wip","state":"opened","draft":true,"author":null,"labels":["doc"],"created_at":"2026-10-02T08:00:00Z","source_branch":"wip","target_branch":"main"}]"#;
        let pulls: Vec<Pull> = serde_json::from_str::<Vec<GlMr>>(json).unwrap().into_iter().map(Pull::from).collect();
        assert_eq!(pulls[0].state, State::Merged);
        assert_eq!(pulls[1].state, State::Draft);
        assert_eq!(pulls[1].base, "main");
    }

    /// Needs gh logged in, and the network; fetches the first pull request's commits.
    #[test]
    #[ignore]
    fn reads_this_repository() {
        let root = std::env::current_dir().unwrap();
        let t = crate::i18n::Lang::Fr.strings();
        let pulls = read_list(&root, t).expect("gh pr list");
        if let Some(first) = pulls.first() {
            let d = read_detail(&root, first.number, t).expect("gh pr view");
            let files = read_files(&root, &d).expect("files");
            assert!(!files.files.is_empty());
        }
    }
}
