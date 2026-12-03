//! Git without the interface: a folder's repository, where it is hosted (GitHub, GitLab), what
//! changed, the history, the branches, a file compared before and after; asked from the system's `git`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ecolor::Color32;

use crate::i18n::Strings;
use crate::theme::Theme;

/// Past this size a file isn't compared (it would be slow to lay out, and rarely read like that).
pub const MAX_DIFF_BYTES: usize = 4 * 1024 * 1024;
/// The list is read again this often while it is shown.
pub const REFRESH: Duration = Duration::from_secs(3);
/// Commits read at first, and at each "load more".
pub const LOG_PAGE: usize = 300;

/// The repository holding `dir`: its top folder (the one with `.git`). Remembered a few seconds, as it
/// is asked at every frame.
pub fn repo_root(dir: &Path) -> Option<PathBuf> {
    type Roots = HashMap<PathBuf, (Instant, Option<PathBuf>)>;
    static CACHE: Mutex<Option<Roots>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap();
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some((at, root)) = cache.get(dir) {
        if at.elapsed() < Duration::from_secs(3) {
            return root.clone();
        }
    }
    // `.git` is a folder, or a file in a worktree or a submodule.
    let root = dir.ancestors().find(|d| d.join(".git").exists()).map(Path::to_path_buf);
    if cache.len() > 256 {
        cache.clear();
    }
    cache.insert(dir.to_path_buf(), (Instant::now(), root.clone()));
    root
}

/// The repositories right inside `dir`, when it isn't one itself: a folder of projects, each its own
/// repository (as VS Code finds them). Remembered a few seconds, as `repo_root`.
pub fn child_repos(dir: &Path) -> Vec<PathBuf> {
    type Children = HashMap<PathBuf, (Instant, Vec<PathBuf>)>;
    static CACHE: Mutex<Option<Children>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap();
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some((at, repos)) = cache.get(dir)
        && at.elapsed() < Duration::from_secs(3)
    {
        return repos.clone();
    }
    let mut repos: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.') && e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .filter(|p| p.join(".git").exists())
        .collect();
    repos.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    if cache.len() > 256 {
        cache.clear();
    }
    cache.insert(dir.to_path_buf(), (Instant::now(), repos.clone()));
    repos
}

/// What the git view of `dir` shows: its repository, or `dir` itself when it holds repositories.
pub fn git_root(dir: &Path) -> Option<PathBuf> {
    repo_root(dir).or_else(|| (!child_repos(dir).is_empty()).then(|| dir.to_path_buf()))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ForgeKind {
    GitHub,
    GitLab,
}

/// Where a repository is hosted, from its `origin` remote: shown as a logo in the pane's strip.
#[derive(Clone, PartialEq, Debug)]
pub struct Forge {
    pub kind: ForgeKind,
    /// Its web page: "https://github.com/user/repo".
    pub url: String,
    /// "user/repo".
    pub name: String,
}

/// The forge of the repository `root` (from `repo_root`), when GitHub or GitLab. Read from `.git/config`
/// without running `git`, and remembered a few seconds as it is asked at every frame.
pub fn forge(root: &Path) -> Option<Forge> {
    type Forges = HashMap<PathBuf, (Instant, Option<Forge>)>;
    static CACHE: Mutex<Option<Forges>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap();
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some((at, forge)) = cache.get(root)
        && at.elapsed() < Duration::from_secs(5)
    {
        return forge.clone();
    }
    let forge = git_dir_config(root).and_then(|c| origin_url(&c)).and_then(|u| forge_of(&u));
    if cache.len() > 256 {
        cache.clear();
    }
    cache.insert(root.to_path_buf(), (Instant::now(), forge.clone()));
    forge
}

/// The repository's `config`. In a worktree or a submodule `.git` is a file ("gitdir: …"), and a
/// worktree's config is in the main repository (its `commondir`).
pub fn git_dir_config(root: &Path) -> Option<String> {
    let dot_git = root.join(".git");
    let dir = if dot_git.is_dir() {
        dot_git
    } else {
        let text = std::fs::read_to_string(&dot_git).ok()?;
        let dir = root.join(text.trim().strip_prefix("gitdir:")?.trim());
        match std::fs::read_to_string(dir.join("commondir")) {
            Ok(common) => dir.join(common.trim()),
            Err(_) => dir,
        }
    };
    std::fs::read_to_string(dir.join("config")).ok()
}

/// The URL of the `origin` remote, else of the first one.
pub fn origin_url(config: &str) -> Option<String> {
    let mut remote: Option<String> = None;
    let mut urls: Vec<(String, String)> = Vec::new();
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            // [remote "origin"]
            remote = line.strip_prefix("[remote")
                .and_then(|r| r.trim().strip_suffix(']'))
                .map(|r| r.trim().trim_matches('"').to_owned());
        } else if let Some(name) = &remote
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "url"
        {
            urls.push((name.clone(), value.trim().trim_matches('"').to_owned()));
        }
    }
    let origin = urls.iter().position(|(n, _)| n == "origin").unwrap_or(0);
    (!urls.is_empty()).then(|| urls.swap_remove(origin).1)
}

/// The forge of a remote URL: "git@github.com:user/repo.git", "ssh://git@gitlab.com:2222/group/repo",
/// "https://user:token@github.com/user/repo.git"...
pub fn forge_of(url: &str) -> Option<Forge> {
    let (host, path) = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?,
        // scp style: "git@github.com:user/repo.git".
        None => url.split_once(':')?,
    };
    // Without the user ("git@", "user:token@") and the port.
    let host = host.rsplit('@').next()?;
    let host = host.split(':').next()?.to_lowercase();
    let kind = if host.contains("github") {
        ForgeKind::GitHub
    } else if host.contains("gitlab") {
        ForgeKind::GitLab
    } else {
        return None;
    };
    // An alias of ~/.ssh/config such as "github.com-perso" stands for github.com.
    let host = ["github.com", "gitlab.com"].into_iter().find(|h| host.starts_with(h)).map(str::to_owned).unwrap_or(host);
    let name = path.trim_matches('/');
    let name = name.strip_suffix(".git").unwrap_or(name).to_owned();
    if name.is_empty() {
        return None;
    }
    Some(Forge { kind, url: format!("https://{host}/{name}"), name })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Status {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflict,
}

impl Status {
    pub fn letter(self) -> &'static str {
        match self {
            Status::Modified => "M",
            Status::Added => "A",
            Status::Deleted => "D",
            Status::Renamed => "R",
            Status::Untracked => "U",
            Status::Conflict => "!",
        }
    }

    pub fn color(self, theme: &Theme) -> Color32 {
        match self {
            Status::Modified => theme.ansi[3],
            Status::Added | Status::Untracked => theme.ansi[2],
            Status::Deleted => theme.ansi[1],
            Status::Renamed => theme.ansi[4],
            Status::Conflict => theme.ansi[5],
        }
    }

    pub fn label(self, t: &Strings) -> &'static str {
        match self {
            Status::Modified => t.git_modified,
            Status::Added => t.git_added,
            Status::Deleted => t.git_deleted,
            Status::Renamed => t.git_renamed,
            Status::Untracked => t.git_untracked,
            Status::Conflict => t.git_conflict,
        }
    }
}

/// A file changed since the last commit, or by a commit (paths from the repository's top).
#[derive(Clone, PartialEq, Debug)]
pub struct FileChange {
    pub path: String,
    /// Its name before, when renamed.
    pub old_path: Option<String>,
    pub status: Status,
}

/// The branch checked out, and how far it is from the one it follows.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Head {
    /// Empty when detached.
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
}

/// The first line of `git status --branch`, without its "## ": "main...origin/main [ahead 1, behind 2]",
/// "No commits yet on main", "HEAD (no branch)".
pub fn parse_head(line: &str) -> Head {
    let line = line.strip_prefix("No commits yet on ").unwrap_or(line);
    if line.starts_with("HEAD (no branch)") {
        return Head::default();
    }
    let (names, counts) = line.split_once(" [").unwrap_or((line, ""));
    let (branch, upstream) = match names.split_once("...") {
        Some((b, u)) => (b, Some(u.to_owned())),
        None => (names, None),
    };
    let mut head = Head { branch: branch.to_owned(), upstream, ..Head::default() };
    for part in counts.trim_end_matches(']').split(", ") {
        if let Some(n) = part.strip_prefix("ahead ") {
            head.ahead = n.parse().unwrap_or(0);
        }
        if let Some(n) = part.strip_prefix("behind ") {
            head.behind = n.parse().unwrap_or(0);
        }
    }
    head
}

/// `git status --porcelain=v1 -z --branch`: the branch, then the files.
pub fn parse_status(out: &[u8]) -> (Head, Vec<FileChange>) {
    let text = String::from_utf8_lossy(out);
    let mut parts = text.split('\0').filter(|p| !p.is_empty());
    let mut head = Head::default();
    let mut files = Vec::new();
    while let Some(entry) = parts.next() {
        if let Some(line) = entry.strip_prefix("## ") {
            head = parse_head(line);
            continue;
        }
        if entry.len() < 4 {
            continue;
        }
        let (xy, path) = entry.split_at(3);
        let (x, y) = (xy.as_bytes()[0], xy.as_bytes()[1]);
        let status = match (x, y) {
            (b'?', b'?') => Status::Untracked,
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => Status::Conflict,
            (b'R', _) | (_, b'R') | (b'C', _) => Status::Renamed,
            (b'A', _) => Status::Added,
            (b'D', _) | (_, b'D') => Status::Deleted,
            _ => Status::Modified,
        };
        // A rename is followed by the old name.
        let old_path = (status == Status::Renamed).then(|| parts.next().map(str::to_owned)).flatten();
        files.push(FileChange { path: path.to_owned(), old_path, status });
    }
    files.sort_by_key(|f| f.path.to_lowercase());
    (head, files)
}

/// `git diff-tree --name-status -z`: "M\0path\0", "R100\0old\0new\0".
pub fn parse_name_status(out: &[u8]) -> Vec<FileChange> {
    let text = String::from_utf8_lossy(out);
    let mut parts = text.split('\0').filter(|p| !p.is_empty());
    let mut files = Vec::new();
    while let Some(code) = parts.next() {
        let status = match code.as_bytes()[0] {
            b'A' => Status::Added,
            b'D' => Status::Deleted,
            b'R' | b'C' => Status::Renamed,
            b'U' => Status::Conflict,
            _ => Status::Modified,
        };
        let old_path = if status == Status::Renamed { parts.next().map(str::to_owned) } else { None };
        let Some(path) = parts.next() else { break };
        files.push(FileChange { path: path.to_owned(), old_path, status });
    }
    files.sort_by_key(|f| f.path.to_lowercase());
    files
}

/// A name shown next to a commit.
#[derive(Clone, PartialEq, Debug)]
pub enum Ref {
    /// The branch checked out ("HEAD" when detached).
    Head(String),
    Branch(String),
    Tag(String),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Commit {
    pub hash: String,
    pub short: String,
    /// The first parent (None for the first commit).
    pub parent: Option<String>,
    pub merge: bool,
    pub author: String,
    pub email: String,
    /// Seconds since 1970.
    pub time: i64,
    pub subject: String,
    pub refs: Vec<Ref>,
}

/// Fields split by 0x1f, commits by 0x1e; the subject last, as it may hold anything.
pub const LOG_FORMAT: &str = "--format=%H%x1f%h%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%D%x1f%s%x1e";

pub fn parse_log(out: &[u8]) -> Vec<Commit> {
    String::from_utf8_lossy(out)
        .split('\x1e')
        .filter_map(|record| {
            let f: Vec<&str> = record.trim_start_matches('\n').splitn(8, '\x1f').collect();
            if f.len() < 8 {
                return None;
            }
            let parents: Vec<&str> = f[2].split(' ').filter(|p| !p.is_empty()).collect();
            Some(Commit {
                hash: f[0].to_owned(),
                short: f[1].to_owned(),
                parent: parents.first().map(|p| p.to_string()),
                merge: parents.len() > 1,
                author: f[3].to_owned(),
                email: f[4].to_owned(),
                time: f[5].parse().unwrap_or(0),
                subject: f[7].trim_end().to_owned(),
                refs: parse_refs(f[6]),
            })
        })
        .collect()
}

/// `%D`: "HEAD -> main, origin/main, origin/HEAD, tag: v1.0".
pub fn parse_refs(decorations: &str) -> Vec<Ref> {
    decorations
        .split(", ")
        .filter(|r| !r.is_empty() && !r.ends_with("/HEAD"))
        .map(|r| {
            if let Some(b) = r.strip_prefix("HEAD -> ") {
                Ref::Head(b.to_owned())
            } else if let Some(tag) = r.strip_prefix("tag: ") {
                Ref::Tag(tag.to_owned())
            } else if r == "HEAD" {
                Ref::Head(r.to_owned())
            } else {
                Ref::Branch(r.to_owned())
            }
        })
        .collect()
}

/// The branches, the latest used first.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Branches {
    /// Name, and the branch it follows (empty when none).
    pub local: Vec<(String, String)>,
    /// "origin/main".
    pub remote: Vec<String>,
}

pub fn parse_branches(out: &[u8]) -> Branches {
    let mut branches = Branches::default();
    for line in String::from_utf8_lossy(out).lines() {
        let (name, upstream) = line.split_once('\x1f').unwrap_or((line, ""));
        if let Some(b) = name.strip_prefix("refs/heads/") {
            branches.local.push((b.to_owned(), upstream.to_owned()));
        } else if let Some(r) = name.strip_prefix("refs/remotes/") {
            if !r.ends_with("/HEAD") {
                branches.remote.push(r.to_owned());
            }
        }
    }
    branches
}

pub fn git(root: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root).args(["-c", "log.showSignature=false"]);
    // Reads never take the index lock (a commit typed meanwhile in the terminal would fail); nothing
    // asks for a password, as nobody could type it.
    cmd.env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0").stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// Its output, or what it said on failure.
pub fn run(mut cmd: Command) -> Result<Vec<u8>, String> {
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

pub fn read_status(root: &Path) -> Result<(Head, Vec<FileChange>), String> {
    let mut cmd = git(root);
    cmd.args(["status", "--porcelain=v1", "-z", "--branch", "--untracked-files=all"]);
    run(cmd).map(|out| parse_status(&out))
}

pub fn read_log(root: &Path, limit: usize) -> Result<Vec<Commit>, String> {
    let mut cmd = git(root);
    cmd.args(["log", &format!("-n{limit}"), LOG_FORMAT, "HEAD", "--"]);
    match run(cmd) {
        Ok(out) => Ok(parse_log(&out)),
        // No commit yet.
        Err(e) if e.contains("unknown revision") || e.contains("does not have any commits") => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

pub fn read_branches(root: &Path) -> Result<Branches, String> {
    let mut cmd = git(root);
    cmd.args(["for-each-ref", "--sort=-committerdate", "--format=%(refname)%1f%(upstream:short)", "refs/heads", "refs/remotes"]);
    run(cmd).map(|out| parse_branches(&out))
}

/// A commit's whole message, and the files it changed (compared with its first parent).
pub fn read_commit(root: &Path, hash: &str, parent: Option<&str>) -> Result<(String, Vec<FileChange>), String> {
    let mut cmd = git(root);
    cmd.args(["show", "-s", "--format=%B", hash]);
    let message = String::from_utf8_lossy(&run(cmd)?).trim().to_owned();
    let mut cmd = git(root);
    cmd.args(["diff-tree", "-r", "-z", "-M", "--name-status", "--no-commit-id"]);
    match parent {
        Some(p) => cmd.args([p, hash]),
        None => cmd.args(["--root", hash]),
    };
    Ok((message, parse_name_status(&run(cmd)?)))
}

/// What changes the repository, asked from the branch menu or the top bar.
#[derive(Clone, PartialEq, Debug)]
pub enum Op {
    Switch(String),
    /// Check out a remote branch as a new local one following it.
    Track(String),
    Create(String),
    Fetch,
}

pub fn run_op(root: &Path, op: &Op) -> Result<(), String> {
    let mut cmd = git(root);
    match op {
        Op::Switch(b) => cmd.args(["switch", b]),
        Op::Track(r) => cmd.args(["switch", "--track", r]),
        Op::Create(b) => cmd.args(["switch", "-c", b]),
        Op::Fetch => cmd.args(["fetch", "--prune"]),
    };
    run(cmd).map(|_| ())
}

pub use crate::i18n::ago;

pub fn date(time: i64, format: &str) -> String {
    use chrono::TimeZone as _;
    chrono::Local.timestamp_opt(time, 0).single().map(|d| d.format(format).to_string()).unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum RowKind {
    Same,
    Removed,
    Added,
    Changed,
}

/// A line of the comparison: the old line on the left, the new one on the right (with their numbers).
#[derive(Clone, PartialEq, Debug)]
pub struct Row {
    pub left: Option<(usize, String)>,
    pub right: Option<(usize, String)>,
    pub kind: RowKind,
}

/// The two versions of a file, compared.
#[derive(Clone, PartialEq)]
pub enum Diff {
    /// `widest`: the longest line, in characters.
    Rows { rows: Vec<Row>, hunks: Vec<usize>, added: usize, removed: usize, widest: usize },
    Binary,
    TooBig,
}

/// Lines side by side: unchanged lines face each other, removed ones on the left, added ones on the
/// right, changed ones facing their replacement.
pub fn compare(before: &str, after: &str) -> Diff {
    let old: Vec<&str> = before.split_inclusive('\n').collect();
    let new: Vec<&str> = after.split_inclusive('\n').collect();
    let deadline = Instant::now() + Duration::from_secs(2);
    let ops = similar::capture_diff_slices_deadline(similar::Algorithm::Myers, &old, &new, Some(deadline));
    let line = |s: &str| s.trim_end_matches(['\n', '\r']).replace('\t', "    ");
    let (mut rows, mut hunks, mut added, mut removed) = (Vec::new(), Vec::new(), 0, 0);
    for op in ops {
        let (tag, o, n) = op.as_tag_tuple();
        if tag != similar::DiffTag::Equal {
            hunks.push(rows.len());
        }
        match tag {
            similar::DiffTag::Equal => {
                for (i, j) in o.zip(n) {
                    rows.push(Row { left: Some((i + 1, line(old[i]))), right: Some((j + 1, line(new[j]))), kind: RowKind::Same });
                }
            }
            similar::DiffTag::Delete => {
                removed += o.len();
                rows.extend(o.map(|i| Row { left: Some((i + 1, line(old[i]))), right: None, kind: RowKind::Removed }));
            }
            similar::DiffTag::Insert => {
                added += n.len();
                rows.extend(n.map(|j| Row { left: None, right: Some((j + 1, line(new[j]))), kind: RowKind::Added }));
            }
            similar::DiffTag::Replace => {
                removed += o.len();
                added += n.len();
                let (o, n): (Vec<usize>, Vec<usize>) = (o.collect(), n.collect());
                for k in 0..o.len().max(n.len()) {
                    let left = o.get(k).map(|&i| (i + 1, line(old[i])));
                    let right = n.get(k).map(|&j| (j + 1, line(new[j])));
                    let kind = match (&left, &right) {
                        (Some(_), Some(_)) => RowKind::Changed,
                        (Some(_), None) => RowKind::Removed,
                        _ => RowKind::Added,
                    };
                    rows.push(Row { left, right, kind });
                }
            }
        }
    }
    let widest = rows.iter().flat_map(|r| [&r.left, &r.right]).flatten().map(|(_, l)| l.chars().count()).max().unwrap_or(0);
    Diff::Rows { rows, hunks, added, removed, widest }
}

/// A file at a commit (empty when it wasn't there).
pub fn blob(root: &Path, rev: &str, path: &str) -> Vec<u8> {
    let mut cmd = git(root);
    cmd.arg("show").arg(format!("{rev}:{path}"));
    run(cmd).unwrap_or_default()
}

/// A file before and after, compared: in the last commit and now (`commit` None), or in a commit's
/// first parent and in the commit.
pub fn read_diff(root: &Path, change: &FileChange, commit: Option<(&str, Option<&str>)>) -> Result<Diff, String> {
    let old_name = change.old_path.as_deref().unwrap_or(&change.path);
    let (before_rev, after_rev) = match commit {
        None => (Some("HEAD"), None),
        Some((hash, parent)) => (parent, Some(hash)),
    };
    let before = match (before_rev, change.status) {
        (None, _) | (_, Status::Untracked | Status::Added) => Vec::new(),
        (Some(rev), _) => blob(root, rev, old_name),
    };
    let after = match (after_rev, change.status) {
        (_, Status::Deleted) => Vec::new(),
        (Some(rev), _) => blob(root, rev, &change.path),
        (None, _) => std::fs::read(root.join(&change.path)).unwrap_or_default(),
    };
    if before.len().max(after.len()) > MAX_DIFF_BYTES {
        return Ok(Diff::TooBig);
    }
    let binary = |b: &[u8]| b[..b.len().min(8000)].contains(&0);
    if binary(&before) || binary(&after) {
        return Ok(Diff::Binary);
    }
    Ok(compare(&String::from_utf8_lossy(&before), &String::from_utf8_lossy(&after)))
}

/// Which file a comparison is of: the commit (None: the working copy), and the path.
pub type DiffKey = (Option<String>, String);

