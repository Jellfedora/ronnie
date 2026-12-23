//! Claude's plan usage, shown above the panes where Claude Code runs. Claude Code hands its status line
//! command the usage of the 5-hour session and of the week (claude.ai Pro and Max plans, see
//! https://code.claude.com/docs/en/statusline): `ronnie claude-statusline` is that command. It keeps
//! them in claude-usage.json for the window (one file per Claude account, see `account`), then prints the status line, or runs the one configured
//! before Ronnie's (kept aside, and put back when Ronnie's is removed).
//!
//! Claude Code's hooks tell when Claude is done or waits for the user: `ronnie claude-hook` leaves an
//! event for the Ronnie whose pane it runs in (RONNIE_PANE, RONNIE_CLAUDE_EVENTS), which tells the user
//! when that pane isn't on screen. And as a session starts in a Ronnie pane, it tells Claude what Ronnie
//! offers (its Node.js versions, its mail catcher, its SSH servers…), for Claude to suggest them, and
//! the user's other projects lately (see `crate::worklog`, fed by the requests made in the panes).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// One usage window: how much of it is used, and when it starts again.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Window {
    /// 0 to 100.
    pub used_percentage: f32,
    /// Unix seconds.
    pub resets_at: i64,
}

impl Window {
    /// Used now: nothing once the window started again (Claude Code tells the new figure at its next
    /// answer).
    pub fn used_now(&self, now: i64) -> f32 {
        if now >= self.resets_at { 0.0 } else { self.used_percentage.clamp(0.0, 100.0) }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Usage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub five_hour: Option<Window>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seven_day: Option<Window>,
    /// When Claude Code last told (Unix seconds).
    #[serde(default)]
    pub updated: i64,
    /// What each session (Claude Code's `session_id`) told last: an idle session tells its figures
    /// again every minute, a repeat that must not undo a lower figure told since (a limit reset early).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub sessions: std::collections::BTreeMap<String, Told>,
    /// The Ronnie panes (their RONNIE_PANE) this account's Claude Code told from, and when: a pane
    /// shows the usage of the account that told from it last.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub panes: std::collections::BTreeMap<String, i64>,
}

/// The figures a session told last, and when.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Told {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub five_hour: Option<Window>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seven_day: Option<Window>,
    pub at: i64,
}

impl Usage {
    /// From the status line input: None when it has no usage (not a Pro / Max plan, or before the
    /// session's first answer).
    fn from_status(input: &Value, now: i64) -> Option<Self> {
        let limits = input.get("rate_limits")?;
        let window = |key: &str| serde_json::from_value::<Window>(limits.get(key)?.clone()).ok();
        let usage = Usage { five_hour: window("five_hour"), seven_day: window("seven_day"), updated: now, sessions: Default::default(), panes: Default::default() };
        (usage.five_hour.is_some() || usage.seven_day.is_some()).then_some(usage)
    }

    /// What `session` just told, with what was kept (`older`, maybe told by other sessions). Each
    /// session tells the figures of its own last answer, and an idle one tells them again every minute:
    /// figures that changed since the session last told are the latest, even lower (a limit reset
    /// early); a repeat changes nothing, unless it tells a later window. A window earlier than the one
    /// kept is never taken back.
    fn merged(mut self, older: Option<&Usage>, session: Option<&str>, pane: Option<&str>) -> Usage {
        let mut panes = older.map(|o| o.panes.clone()).unwrap_or_default();
        if let Some(p) = pane {
            panes.insert(p.to_owned(), self.updated);
        }
        // Panes silent for over a day are forgotten.
        let at = self.updated;
        panes.retain(|_, t| at - *t < 86400);
        self.panes = panes;
        let told = Told { five_hour: self.five_hour, seven_day: self.seven_day, at: self.updated };
        let mut sessions = older.map(|o| o.sessions.clone()).unwrap_or_default();
        let fresh = session.is_none_or(|s| sessions.get(s).is_none_or(|t| (t.five_hour, t.seven_day) != (told.five_hour, told.seven_day)));
        if let Some(s) = session {
            sessions.insert(s.to_owned(), told);
            // Sessions silent for over a week are forgotten.
            sessions.retain(|_, t| told.at - t.at < 8 * 86400);
        }
        let Some(older) = older else {
            self.sessions = sessions;
            return self;
        };
        // Claude Code may tell a reset a little apart from one answer to the next.
        const SAME: i64 = 600;
        let pick = |new: Option<Window>, old: Option<Window>| match (new, old) {
            (Some(n), Some(o)) if o.resets_at > n.resets_at + SAME => Some(o),
            (Some(n), Some(o)) if !fresh && n.resets_at <= o.resets_at + SAME => Some(o),
            (n, o) => n.or(o),
        };
        Usage { five_hour: pick(self.five_hour, older.five_hour), seven_day: pick(self.seven_day, older.seven_day), updated: self.updated, sessions, panes: self.panes }
    }
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// The Claude account this Claude Code runs with: None for the usual one (~/.claude), else a name made
/// from its folder (CLAUDE_CONFIG_DIR), e.g. "claude-pro" for ~/.claude-pro. Each account has its own
/// plan, so its own usage.
fn account() -> Option<String> {
    let dir = PathBuf::from(std::env::var_os("CLAUDE_CONFIG_DIR")?);
    let usual = directories::BaseDirs::new().map(|b| b.home_dir().join(".claude"));
    let same = |a: &Path, b: &Path| a == b || a.canonicalize().ok().is_some_and(|a| b.canonicalize().ok() == Some(a));
    if dir.as_os_str().is_empty() || usual.as_deref().is_some_and(|u| same(&dir, u)) {
        return None;
    }
    let name = dir.file_name()?.to_string_lossy().to_lowercase();
    let slug: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let slug = slug.trim_matches('-');
    (!slug.is_empty()).then(|| slug.to_owned())
}

/// In the installed app's folder, also for a dev build: the usage is the account's, and Claude Code runs
/// the installed app's status line command. claude-usage.json for the usual account,
/// claude-usage-<account>.json for the others.
fn usage_path(account: Option<&str>) -> Option<PathBuf> {
    let name = match account {
        Some(a) => format!("claude-usage-{a}.json"),
        None => "claude-usage.json".into(),
    };
    crate::config::official_dir().map(|d| d.join(name))
}

/// The status line configured before Ronnie's, kept to run it and to put it back.
fn previous_path() -> Option<PathBuf> {
    crate::config::config_dir().map(|d| d.join("claude-statusline-previous.json"))
}

fn read_usage_at(path: &Path) -> Option<Usage> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// The last usage each account's Claude Code told: the usual account first (None), then the others.
pub fn read_usages() -> Vec<(Option<String>, Usage)> {
    let mut out = Vec::new();
    if let Some(u) = usage_path(None).and_then(|p| read_usage_at(&p)) {
        out.push((None, u));
    }
    let Some(dir) = crate::config::official_dir() else { return out };
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(account) = name.strip_prefix("claude-usage-").and_then(|n| n.strip_suffix(".json")) else { continue };
        if let Some(u) = read_usage_at(&entry.path()) {
            out.push((Some(account.to_owned()), u));
        }
    }
    out
}

/// The usage to show in the pane `token`: that of the account whose Claude Code told from it last,
/// else (nothing told from it yet) the usual account's, else the only one known.
pub fn usage_for_pane<'a>(usages: &'a [(Option<String>, Usage)], token: Option<&str>) -> Option<&'a Usage> {
    let told = token.and_then(|t| usages.iter().filter_map(|(_, u)| u.panes.get(t).map(|at| (*at, u))).max_by_key(|(at, _)| *at));
    if let Some((_, u)) = told {
        return Some(u);
    }
    usages.iter().find(|(a, _)| a.is_none()).or((usages.len() == 1).then(|| &usages[0])).map(|(_, u)| u)
}

/// The account whose Claude Code told from pane `token` last (None inside: the usual one), if any did.
pub fn account_for_pane(usages: &[(Option<String>, Usage)], token: Option<&str>) -> Option<Option<String>> {
    let token = token?;
    usages.iter().filter_map(|(a, u)| u.panes.get(token).map(|at| (*at, a))).max_by_key(|(at, _)| *at).map(|(_, a)| a.clone())
}

/// More than one Claude Code account on this computer (looked at once a minute).
pub fn several_accounts() -> bool {
    static SEEN: std::sync::Mutex<Option<(std::time::Instant, bool)>> = std::sync::Mutex::new(None);
    let mut seen = SEEN.lock().unwrap();
    if let Some((at, several)) = *seen
        && at.elapsed() < std::time::Duration::from_secs(60)
    {
        return several;
    }
    let several = account_dirs().len() > 1;
    *seen = Some((std::time::Instant::now(), several));
    several
}

/// Replaces `path` with `text` all at once (a reader never sees half a file).
pub fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Claude Code's folder: its settings, its conversations.
pub fn config_dir() -> Option<PathBuf> {
    match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(dir) => Some(PathBuf::from(dir)),
        None => Some(directories::BaseDirs::new()?.home_dir().join(".claude")),
    }
}

/// Claude Code's user settings.
fn settings_path() -> Option<PathBuf> {
    Some(config_dir()?.join("settings.json"))
}

fn read_settings() -> Result<serde_json::Map<String, Value>, String> {
    let Some(path) = settings_path() else { return Err("no home directory".into()) };
    match std::fs::read_to_string(&path) {
        Ok(text) if text.trim().is_empty() => Ok(Default::default()),
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(map)) => Ok(map),
            _ => Err(format!("{} : JSON invalide", path.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(format!("{} : {e}", path.display())),
    }
}

fn write_settings(map: serde_json::Map<String, Value>) -> Result<(), String> {
    let path = settings_path().ok_or("no home directory")?;
    let text = serde_json::to_string_pretty(&Value::Object(map)).map_err(|e| e.to_string())? + "\n";
    write_atomic(&path, &text).map_err(|e| format!("{} : {e}", path.display()))
}

/// The command Claude Code runs for its status line: this Ronnie.
fn status_command() -> String {
    ronnie_command("claude-statusline")
}

/// This Ronnie run with `arg`, quoted for the shell Claude Code runs it with.
pub(crate) fn ronnie_command(arg: &str) -> String {
    let exe = crate::update::appimage().or_else(|| std::env::current_exe().ok()).map(|p| p.display().to_string()).unwrap_or_else(|| "ronnie".into());
    let quoted = if cfg!(windows) {
        format!("\"{exe}\"")
    } else if exe.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c)) {
        exe
    } else {
        format!("'{}'", exe.replace('\'', "'\\''"))
    };
    format!("{quoted} {arg}")
}

fn is_ours(status_line: Option<&Value>) -> bool {
    status_line.and_then(|s| s.get("command")).and_then(Value::as_str).is_some_and(|c| c.trim_end().ends_with(" claude-statusline"))
}

/// Claude Code tells Ronnie its usage (Ronnie's status line command is set).
pub fn connected() -> bool {
    read_settings().is_ok_and(|s| is_ours(s.get("statusLine")))
}

/// At launch (official builds, unless the user removed it): Ronnie set as Claude Code's status line
/// command, or its path updated if the app moved. Nothing when Claude Code isn't installed.
pub fn ensure_connected() -> Result<(), String> {
    if !installed() {
        return Ok(());
    }
    let settings = read_settings()?;
    let command = settings.get("statusLine").and_then(|s| s.get("command")).and_then(Value::as_str);
    if command == Some(status_command().as_str()) {
        return Ok(());
    }
    connect()
}

/// Makes Ronnie Claude Code's status line command (the one set before still runs, through it).
pub fn connect() -> Result<(), String> {
    let mut settings = read_settings()?;
    if let Some(previous) = settings.get("statusLine").filter(|s| !is_ours(Some(s))) {
        let path = previous_path().ok_or("no config directory")?;
        write_atomic(&path, &previous.to_string()).map_err(|e| e.to_string())?;
    }
    // Refreshed every minute too: the percentages move while the session waits.
    settings.insert("statusLine".into(), json!({ "type": "command", "command": status_command(), "refreshInterval": 60 }));
    write_settings(settings)?;
    crate::log::info("claude: status line set");
    Ok(())
}

/// Puts back the status line set before Ronnie's (or none).
pub fn disconnect() -> Result<(), String> {
    let mut settings = read_settings()?;
    let previous = previous_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok());
    match previous {
        Some(previous) => settings.insert("statusLine".into(), previous),
        None => settings.remove("statusLine"),
    };
    write_settings(settings)?;
    if let Some(p) = previous_path() {
        let _ = std::fs::remove_file(p);
    }
    crate::log::info("claude: status line removed");
    Ok(())
}

/// `ronnie claude-statusline`: run by Claude Code with the session's state on stdin.
pub fn run_statusline() {
    let mut input = Vec::new();
    let _ = std::io::stdin().take(4 << 20).read_to_end(&mut input);
    let status: Value = serde_json::from_slice(&input).unwrap_or(Value::Null);
    let account = account();
    if let (Some(usage), Some(path)) = (Usage::from_status(&status, now()), usage_path(account.as_deref())) {
        let session = status.get("session_id").and_then(Value::as_str);
        let pane = std::env::var("RONNIE_PANE").ok();
        let usage = usage.merged(read_usage_at(&path).as_ref(), session, pane.as_deref());
        if let Ok(text) = serde_json::to_string(&usage) {
            let _ = write_atomic(&path, &text);
        }
    }
    // The status line set before Ronnie's, as it was.
    let previous = previous_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok());
    if let Some(command) = previous.as_ref().and_then(|p| p.get("command")).and_then(Value::as_str) {
        let mut cmd = if cfg!(windows) {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", command]);
            c
        } else {
            let mut c = std::process::Command::new("sh");
            c.args(["-c", command]);
            c
        };
        if let Ok(mut child) = cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::inherit()).spawn() {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(&input);
            }
            let _ = child.wait();
        }
        return;
    }
    println!("{}", status_text(&status));
}

/// The hooks Ronnie sets to tell when Claude is done, or asks the user (a permission, a question).
const NOTIFY_HOOKS: [(&str, Option<&str>); 2] = [("Stop", None), ("Notification", Some("permission_prompt|elicitation_dialog"))];
/// The hook telling Claude what Ronnie offers and the other projects, as its session starts (again
/// after a /clear or a compaction).
const CONTEXT_HOOK: (&str, Option<&str>) = ("SessionStart", None);
/// The hook noting what the user asks, for the other sessions (see `crate::worklog`).
const PROMPT_HOOK: (&str, Option<&str>) = ("UserPromptSubmit", None);

/// The hooks wanted: those telling when Claude is done (`notify`), the one telling Claude about Ronnie
/// (`context`), those sharing what the user works on between the sessions (`worklog`).
fn wanted_hooks(notify: bool, context: bool, worklog: bool) -> Vec<(&'static str, Option<&'static str>)> {
    let mut hooks = if notify { NOTIFY_HOOKS.to_vec() } else { Vec::new() };
    if context || worklog {
        hooks.push(CONTEXT_HOOK);
    }
    if worklog {
        hooks.push(PROMPT_HOOK);
    }
    hooks
}

fn is_our_hook(hook: &Value) -> bool {
    hook.get("command").and_then(Value::as_str).is_some_and(|c| c.trim_end().ends_with(" claude-hook"))
}

/// The commands of the hooks set for `event`.
fn hook_commands<'a>(settings: &'a serde_json::Map<String, Value>, event: &str) -> impl Iterator<Item = &'a Value> {
    let groups = settings.get("hooks").and_then(|h| h.get(event)).and_then(Value::as_array);
    groups.into_iter().flatten().filter_map(|g| g.get("hooks").and_then(Value::as_array)).flatten()
}

/// Ronnie's hooks taken out of the settings, the user's own kept (and nothing left empty).
fn strip_hooks(settings: &mut serde_json::Map<String, Value>) {
    let Some(Value::Object(hooks)) = settings.get_mut("hooks") else { return };
    for groups in hooks.values_mut() {
        let Value::Array(groups) = groups else { continue };
        for group in groups.iter_mut() {
            if let Some(Value::Array(list)) = group.get_mut("hooks") {
                list.retain(|h| !is_our_hook(h));
            }
        }
        groups.retain(|g| g.get("hooks").and_then(Value::as_array).is_none_or(|l| !l.is_empty()));
    }
    hooks.retain(|_, groups| groups.as_array().is_none_or(|g| !g.is_empty()));
    if hooks.is_empty() {
        settings.remove("hooks");
    }
}

/// Claude Code is installed (its settings folder is there).
pub fn installed() -> bool {
    settings_path().and_then(|p| p.parent().map(std::path::Path::exists)).unwrap_or(false)
}

/// At launch (official builds, unless the user turned them off): Ronnie's hooks set, or their path
/// updated if the app moved. Nothing when Claude Code isn't installed.
pub fn ensure_hooks(notify: bool, context: bool, worklog: bool) -> Result<(), String> {
    if !installed() {
        return Ok(());
    }
    let settings = read_settings()?;
    let command = ronnie_command("claude-hook");
    let set = |event: &str| hook_commands(&settings, event).any(|h| h.get("command").and_then(Value::as_str) == Some(command.as_str()));
    if wanted_hooks(notify, context, worklog).iter().all(|(event, _)| set(event)) {
        return Ok(());
    }
    set_hooks(notify, context, worklog)
}

/// Sets the hooks wanted (next to the user's own), and only those of Ronnie's.
pub fn set_hooks(notify: bool, context: bool, worklog: bool) -> Result<(), String> {
    let mut settings = read_settings()?;
    strip_hooks(&mut settings);
    let wanted = wanted_hooks(notify, context, worklog);
    if !wanted.is_empty() {
        let hooks = settings.entry("hooks").or_insert_with(|| json!({}));
        let Value::Object(hooks) = hooks else { return Err("~/.claude/settings.json : \"hooks\" n'est pas un objet".into()) };
        for (event, matcher) in wanted {
            let mut group = json!({ "hooks": [{ "type": "command", "command": ronnie_command("claude-hook"), "timeout": 10 }] });
            if let Some(m) = matcher {
                group["matcher"] = json!(m);
            }
            match hooks.entry(event).or_insert_with(|| json!([])) {
                Value::Array(groups) => groups.push(group),
                other => *other = json!([group]),
            }
        }
    }
    write_settings(settings)?;
    crate::log::info(&format!("claude: hooks set (notify {notify}, context {context}, worklog {worklog})"));
    Ok(())
}

/// What a hook told: Claude is done, or waits for the user, in a pane of a Ronnie.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Event {
    /// The pane's RONNIE_PANE.
    pub pane: String,
    /// Claude asks something (a permission, a question) rather than being done.
    pub waiting: bool,
    /// What Claude asks, or the start of its last answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl Event {
    /// From a hook's input: None for the events Ronnie doesn't tell.
    fn from_hook(input: &Value, pane: &str) -> Option<Self> {
        let text = |key: &str| input.get(key).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty());
        let (waiting, message) = match text("hook_event_name")? {
            "Stop" => (false, text("last_assistant_message")),
            "Notification" if matches!(text("notification_type"), Some("permission_prompt" | "elicitation_dialog")) => (true, text("message")),
            _ => return None,
        };
        // A line of it: the notification is short.
        let message = message.and_then(|m| m.lines().map(str::trim).find(|l| !l.is_empty())).map(|line| {
            let mut short: String = line.chars().take(140).collect();
            if short.len() < line.len() {
                short.push('…');
            }
            short
        });
        Some(Event { pane: pane.to_owned(), waiting, message })
    }
}

/// The variables a local pane gets, for the hook to reach this Ronnie: the pane's token, and where
/// to leave events (a folder of this process: another Ronnie on the same config has its own).
pub fn pane_env(token: &str) -> Vec<(&'static str, String)> {
    let mut env = vec![("RONNIE_PANE", token.to_owned())];
    if let Some(dir) = events_dir() {
        env.push(("RONNIE_CLAUDE_EVENTS", dir.display().to_string()));
    }
    env
}

pub fn events_dir() -> Option<PathBuf> {
    crate::config::config_dir().map(|d| d.join("claude-events").join(std::process::id().to_string()))
}

/// `ronnie claude-hook`: run by Claude Code with the hook's input on stdin. Outside a Ronnie pane,
/// nothing.
pub fn run_hook() {
    let Ok(pane) = std::env::var("RONNIE_PANE") else { return };
    let mut input = Vec::new();
    let _ = std::io::stdin().take(4 << 20).read_to_end(&mut input);
    let input: Value = serde_json::from_slice(&input).unwrap_or(Value::Null);
    let text = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or_default();
    let cwd = Some(PathBuf::from(text("cwd"))).filter(|c| c.is_absolute()).or_else(|| std::env::current_dir().ok());
    match text("hook_event_name") {
        "SessionStart" => {
            let config = crate::config::load_config().ok();
            // Each part as set (a hook left by an older setting tells nothing more).
            let settings = config.as_ref().map(|c| &c.settings);
            let mut parts = Vec::new();
            if settings.is_none_or(|s| s.claude_context) {
                let node = std::env::var_os("RONNIE_NODE_FILE").and_then(|f| std::fs::read_to_string(f).ok());
                let installed: Vec<(String, PathBuf)> = crate::node::installed().into_iter().filter_map(|v| Some((v.clone(), crate::node::bin_dir(&v)?))).collect();
                parts.push(context(config.as_ref(), node.as_deref().map(str::trim).filter(|b| !b.is_empty()), &installed));
            }
            if settings.is_none_or(|s| s.claude_worklog)
                && let Some(others) = cwd.as_deref().and_then(crate::worklog::session_started)
            {
                parts.push(others);
            }
            if !parts.is_empty() {
                println!("{}", json!({ "hookSpecificOutput": { "hookEventName": "SessionStart", "additionalContext": parts.join("\n\n") } }));
            }
            return;
        }
        // Noted only: nothing printed (it would be added to the request).
        "UserPromptSubmit" => {
            if let Some(cwd) = cwd
                && crate::config::load_config().is_ok_and(|c| c.settings.claude_worklog)
            {
                crate::worklog::prompted(&cwd, text("session_id"), text("prompt"));
            }
            return;
        }
        _ => {}
    }
    let Some(dir) = std::env::var_os("RONNIE_CLAUDE_EVENTS") else { return };
    let Some(event) = Event::from_hook(&input, &pane) else { return };
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    if let Ok(text) = serde_json::to_string(&event) {
        let _ = write_atomic(&PathBuf::from(dir).join(format!("{nanos}-{}.json", std::process::id())), &text);
    }
}

/// What Claude is told about Ronnie as its session starts in a pane: what Ronnie offers, and where it is
/// in Ronnie (in the user's language), then what this pane and this Ronnie have (the pane's Node.js
/// version, `node_bin`, the versions installed, the mail catcher, the servers saved: their names only).
fn context(config: Option<&crate::config::Config>, node_bin: Option<&str>, installed: &[(String, PathBuf)]) -> String {
    let t = config.map_or_else(crate::i18n::Lang::default, |c| c.settings.language).strings();
    let port = config.map_or(crate::mailbox::DEFAULT_PORT, |c| c.settings.mail_port);
    let mut text = format!(
        "This Claude Code session runs in a terminal pane of Ronnie, a terminal app with development tools of its own. \
When one of them fits what the user is doing, suggest it (saying where it is in Ronnie) rather than an outside tool; \
don't list them unasked. Ronnie's labels below are in the user's language.

- Node.js versions, nvm-style, installed in Ronnie's own folder (nothing on the system): each local pane uses one, first in \
its PATH. The user picks it from the pane's bar (green Node badge, \"{node_manage}\") or in the \"{dev}\" category of \
the left column, which installs any nodejs.org version. When a project needs another version, set it on the pane yourself \
(`{ronnie} node <pane> <version>`, see below) rather than installing nvm, fnm, Volta or a system Node; for one command, an installed version's folder can be put \
first in PATH (`PATH=\"<bin folder>:$PATH\" npm test`{path_note}).
- A mail catcher (\"{dev}\" > \"{mail}\"): an SMTP server on 127.0.0.1:{port} (no TLS, any login accepted) that keeps \
every mail sent to it, delivering none, and shows them in Ronnie (HTML, text, headers, source, attachments). To test the \
mails of a project, point its SMTP settings at it instead of suggesting Mailpit or MailHog; the user starts it in Ronnie.
- SSH servers (\"{hosts}\"): saved with their login (key, password, jump host), imported from ~/.ssh/config; each opens \
a terminal and a file browser (upload, download, edit, permissions) with the server's health. You can reach them \
yourself: those logging in with a key take the `ssh` command given below (non-interactive, `ssh … 'command'`); those \
logging in with a password only go through Ronnie, so for them the user runs the commands in the server's terminal.
- Databases (\"{dbs}\"): MariaDB / MySQL and SQL Server, directly or through an SSH server; tables to browse and edit, \
an SQL editor with completion. You can query them too, with their client (`mysql`, `sqlcmd`), through an `ssh -L` port \
forward for those reached through a server; their passwords stay in Ronnie: take the project's own settings (`.env`…) \
or ask the user.
- When the user's question is about a server or a database, say you can look into it and do so, rather than saying \
you have no access. With care: reading (logs, status, files, SELECT) as needed, but anything changing a server or a \
database (writing or deleting files, UPDATE / DELETE / ALTER, migrations, restarts, deploys) is shown to the user \
first and run only once they agree, one change at a time; on production (a name with \"prod\"…) even more so.
- Terminals (\"{local}\"): tabs, splits and profiles (a project's tab saved with its folder and panes); beside them the \
profile's files, its git (changes, history, issues) and an editor. Ronnie tells the user when you are done or wait for \
them while this pane isn't on screen.
- Notes (\"{notes}\", in the left column): Markdown notes in folders.
- Processes that keep running or that the user may want to watch (dev servers, watchers, long builds or test \
runs): start them in a pane of Ronnie with `{ronnie} run <command>` (a pane beside yours), not in your own shell's \
background; follow them with `{ronnie} output <pane>`. Short commands whose result you need stay in your shell.
- PHP projects (\"{php_projects}\" in the left column): each a folder of the folder of the projects, served by \
Ronnie's nginx and PHP (PHP-FPM) at http://<name>.localhost:<port>, with a MySQL or MariaDB of Ronnie's if it has \
a database. For one, use them rather than WAMP, MAMP, Valet, Docker or Homebrew: `{ronnie} projects` (the folder, \
each project, the versions installed), `project new <name> [--kind php|laravel|wordpress|prestashop] [--php V] \
[--db none|mysql|mariadb]` (its folder made, empty: put the site in it, with composer, git clone…), `project set`, \
`project start|stop`; existing code from elsewhere is copied into the folder of the projects (it shows up). Pick the \
PHP the project needs (composer.json's `require.php`, its framework's version): `{ronnie} env` lists the versions \
installed (PHP with its `php` program, for composer), `env available php|nginx|mysql|mariadb` those published; \
say which you would install and why, and install (`env install php 8.3`, `env install nginx stable`…) only once \
the user agrees. Then start it and give its address.
- Project tracking (\"{track}\" in the left column), kept on this computer: \
per project (a client each) the tasks done with their duration and description, each charged to an hour counter (the \
hours a client bought; several in turn, a new one opened once one is used up), a quote, offered, or maintenance. Use \
`{ronnie} track` for it: `track` (the projects, time spent, hours left), `track show <project>`, `track task <project> \
<duration> <description…> [--day D] [--counter [C] | --quote Q | --free | --maintenance] [--by NAME]` (--by: who asked for it), `track new <name> --client \
C` (a new client is its first project), `track counter <project> <hours> [label]`, `track quote <project> <label> \
[--number N] [--hours H]`; a quote splits into planned tasks and \
sub-tasks: `track item <project> <title> --quote Q [--parent I] [--hours H] [--body MD]`, `track item status <project> \
<item> todo|doing|done`, and time logged on one with `track task … --item I`. Descriptions are Markdown (bold, lists, \
boxes, tables). When the user asks to log a task, \
make a client or a counter, do it. When you have finished a piece of work for a project that is tracked, you may \
propose once to log it: a short description in the user's language and an estimate of the time it took the user \
(ask, or let them correct it), charged as they say; never log anything without their agreement. A counter used \
up (the answer says so): propose a new one to the user.
- When the user asks to start a project (\"lance le site X\"…): first look at the saved profiles (`panes` lists them \
with their folders): one matching the project, by its name or its folders, opens with `{ronnie} profile open \
<name>`, never a second one made for it. Else find its folder and see what it is made of (an API and a front, \
a worker…: its folders, package.json scripts, docker-compose, README) and start it all in ONE tab named after the \
project, one pane per part: `{ronnie} tab --name <project> --cwd <api folder> <api command>` gives the tab's first \
pane, then each other part splits it, `{ronnie} run --in <that pane> --name front --cwd <front folder> <front \
command>` (`--down` to stack them). Check their output, say where it runs (URL, port), and offer to save the tab \
as a profile (`{ronnie} profile`, each pane's `startup` its command) so it starts in one go next time. A profile \
already there for it that lacks a part (the front…) is changed, not doubled: the same JSON with its name and \
`\"replace\": true`, once the user agrees.
- You can drive this Ronnie from here with `{ronnie}`: `{ronnie} help` lists every command with its options, \
read it before guessing one: `panes` (every window, tab, \
pane with its number, folder, program and Node.js, and the saved profiles), `run <command>` (a pane split off yours \
running it: a dev server, a watcher… rather than in the background of your own shell; `--in <pane>` splits that \
pane instead, in any tab), `output <pane>` (what a pane \
shows), `tab`, `type <pane> <text>` (`--no-enter`: without Return), `keys <pane> <key…>` (ctrl-c to stop what \
runs, esc, enter, arrows, q…: restart a dev server yourself with `keys <pane> ctrl-c` then `type <pane> <command>`, \
answer a prompt, quit a pager), `cd <pane> <dir>`, `node <pane> <version|system>`, \
`node available`, `node install <latest|lts|22|vX.Y.Z>`, `rename`, `close`, `profile` (save one, its JSON on \
stdin; `profile open <name>`), `ssh` (the SSH servers saved) / `ssh add <name> <[user@]host[:port]> [--key FILE] \
[--jump J] [--group G] [--dir D] [--auth auto|key|password|ask|interactive]` (save one when the user asks: never \
a password, on the command line or elsewhere; for one logging in by password, the user types it in Ronnie), \
`music` (the music player and the user's music server: `music help`; asked for songs to hear, search, pick and \
`music play <ids>` at once), `notes` / `notes show <id>` (read \
the user's notes), `note` (add one; `note --edit <id>` replaces a note's text, `note --append <id>` adds at its \
end), `mails` / `mails show <id|last>` (the mails caught by the mail catcher: check a \
project's mails yourself), `open <file>` and `show <pane|notes|mails|dev|music|track|ssh|db|settings…>`. When the user asks for a note \
(\"crée-moi une note\"…), pipe its Markdown (first line `# Title`) to `{ronnie} note`, `--folder \"<name>\"` to file it \
(else it goes in \"{notes_default}\"); never write notes.json (Ronnie keeps the notes in memory). The user lets you \
drive Ronnie: `show` changes their view at once (\"mets-moi sur …\": do it), `profile open <name>` opens a profile \
and shows it; other new tabs open in the background. Typing in \
or closing a pane where something runs (`running …` in `panes`) interrupts the user's work: ask them first. For a \
new project needing Node.js, propose the newest version (`node available`), install it once the user agrees, and set \
it on the project's panes.",
        // Claude Code runs its commands in Git Bash there: C:\Users\… is written /c/Users/….
        path_note = if cfg!(windows) { "; in Git Bash, the folder written /c/Users/…" } else { "" },
        node_manage = t.node_manage,
        dev = t.cat_dev,
        mail = t.mail_title,
        hosts = t.home_hosts,
        dbs = t.home_databases,
        local = t.cat_local,
        notes = t.notes,
        notes_default = t.notes_default,
        php_projects = t.cat_projects,
        track = t.cat_track,
        ronnie = ronnie_command("").trim_end(),
    );
    text.push_str("\n\nThis pane and this Ronnie now:");
    // The version is its folder's name: <versions>/v22.11.0/bin (on Windows, the version's folder itself).
    let pane_version = node_bin.map(|bin| {
        let path = std::path::Path::new(bin);
        let dir = if path.file_name().is_some_and(|n| n == "bin") { path.parent().unwrap_or(path) } else { path };
        dir.file_name().map_or_else(|| bin.to_owned(), |n| n.to_string_lossy().into_owned())
    });
    text.push_str(&match pane_version {
        Some(v) => format!("\n- This pane's Node.js: {v} (Ronnie's)."),
        None => "\n- This pane uses no Node.js version of Ronnie's (the system's, if any).".to_owned(),
    });
    if installed.is_empty() {
        text.push_str("\n- No Node.js version installed in Ronnie yet.");
    } else {
        let list: Vec<String> = installed.iter().map(|(v, bin)| format!("{v} ({})", bin.display())).collect();
        text.push_str(&format!("\n- Node.js versions installed in Ronnie, with their bin folder: {}.", list.join(", ")));
    }
    let running = config.is_some_and(|c| c.settings.mail_running);
    text.push_str(&format!("\n- The mail catcher is {} (port {port}).", if running { "running" } else { "stopped" }));
    if let Some(config) = config {
        if !config.settings.track_profiles.is_empty() {
            // Which tracked project a profile is (the projects' ids: `ronnie track show <id>`).
            let ties: Vec<String> = config.settings.track_profiles.iter().filter_map(|(project, profile)| {
                let p = config.profiles.iter().find(|p| p.id == *profile)?;
                Some(format!("profile \"{}\" → project {}", p.name(t.untitled), &project[..8.min(project.len())]))
            }).collect();
            if !ties.is_empty() {
                text.push_str(&format!("\n- Profiles tied to a tracked project: {}.", ties.join(", ")));
            }
        }
        if !config.ssh.is_empty() {
            text.push_str("\n- SSH servers saved in Ronnie:");
            for host in &config.ssh {
                text.push_str(&format!("\n  - {}: {}", host.name, ssh_line(host)));
            }
        }
        if !config.databases.is_empty() {
            text.push_str("\n- Databases saved in Ronnie:");
            for db in &config.databases {
                let mut line = format!("\n  - {} ({}): {}", db.name, db.engine.label(), db.address());
                if let Some(database) = &db.database {
                    line.push_str(&format!(", database {database}"));
                }
                if let Some(host) = db.ssh.and_then(|id| config.ssh.iter().find(|h| h.id == id)) {
                    line.push_str(&format!(", through the SSH server {} (host and port as seen from it)", host.name));
                }
                text.push_str(&line);
            }
        }
    }
    text
}

/// How Claude reaches a saved SSH host: the `ssh` command for one logging in with a key (or ssh's
/// defaults), without prompts; for one needing a password, the user's terminal in Ronnie. A key with
/// a passphrase still takes the command: it works once the key is loaded in ssh-agent.
fn ssh_line(host: &crate::ssh::SshHost) -> String {
    use crate::ssh::SshAuth;
    let key = host.identity_file.as_deref().filter(|_| matches!(host.auth_method(), SshAuth::Key));
    let password = match host.auth_method() {
        SshAuth::Password | SshAuth::Ask | SshAuth::Interactive => true,
        // A PuTTY key: only Ronnie reads it (through its OpenSSH copy).
        SshAuth::Key => key.is_some_and(crate::ssh::is_putty_key),
        SshAuth::Auto => false,
    };
    let protected = matches!(host.auth_method(), SshAuth::Key) && host.password_saved;
    if password {
        return format!("{} (password: through the user)", host.address());
    }
    let mut args = vec!["ssh".to_owned(), "-o".to_owned(), "BatchMode=yes".to_owned()];
    if let Some(port) = host.port.filter(|p| *p != 22) {
        args.extend(["-p".to_owned(), port.to_string()]);
    }
    if let Some(key) = key {
        args.extend(["-i".to_owned(), shell_word(&crate::ssh::expand_home(key).display().to_string()), "-o".to_owned(), "IdentitiesOnly=yes".to_owned()]);
    }
    if let Some(jump) = &host.jump {
        args.extend(["-J".to_owned(), shell_word(jump)]);
    }
    for option in &host.options {
        if let Some((key, value)) = option.trim().split_once(char::is_whitespace) {
            args.extend(["-o".to_owned(), shell_word(&format!("{key}={}", value.trim()))]);
        }
    }
    let target = match &host.user {
        Some(user) => format!("{user}@{}", host.host),
        None => host.host.clone(),
    };
    args.push(shell_word(&target));
    let command = format!("`{}`", args.join(" "));
    if protected {
        return format!("{command} (key with a passphrase: works when it is loaded in ssh-agent, else through the user)");
    }
    command
}

/// A word as the shell reads it: quoted when it holds anything but plain characters.
fn shell_word(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "@%+=:,./_-~".contains(c)) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// What Claude asked this Ronnie (see `crate::drive`), with when it came.
pub type Asks = std::sync::Arc<std::sync::Mutex<Vec<(crate::drive::Asked, std::time::Instant)>>>;

/// Watches this Ronnie's events folder (ten times a second): the events go to `queue`, Claude's asks
/// to `asks`, and the window is redrawn. Folders left by Ronnies no longer running go away (those are
/// empty).
pub fn watch_events(ctx: crate::waker::Waker, queue: std::sync::Arc<std::sync::Mutex<Vec<(Event, std::time::Instant)>>>, asks: Asks) {
    let Some(dir) = events_dir() else { return };
    let _ = std::fs::remove_dir_all(&dir);
    if let Some(parent) = dir.parent() {
        for entry in std::fs::read_dir(parent).into_iter().flatten().flatten() {
            let _ = std::fs::remove_dir(entry.path());
        }
    }
    let _ = std::thread::Builder::new().name("claude-events".into()).spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            let (mut events, mut asked) = (Vec::new(), Vec::new());
            for path in entries.flatten().map(|e| e.path()) {
                let text = || std::fs::read_to_string(&path).ok();
                match path.extension().and_then(|e| e.to_str()) {
                    Some("json") => events.extend(text().and_then(|t| serde_json::from_str::<Event>(&t).ok())),
                    Some("ask") => asked.extend(text().and_then(|t| serde_json::from_str::<crate::drive::Asked>(&t).ok())),
                    _ => continue,
                }
                let _ = std::fs::remove_file(&path);
            }
            if events.is_empty() && asked.is_empty() {
                continue;
            }
            let now = std::time::Instant::now();
            queue.lock().unwrap().extend(events.into_iter().map(|e| (e, now)));
            asks.lock().unwrap().extend(asked.into_iter().map(|a| (a, now)));
            ctx.request_repaint();
        }
    });
}

/// A note Claude leaves for Ronnie (`ronnie note`): Markdown, its first line the title, and the folder
/// to put it in (by name; None: "Notes"). With `edit`, an existing note's id: its text replaced by
/// this one, or (`append`) this one added at its end.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct NewNote {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub append: bool,
}

/// Where notes wait for Ronnie: one folder for every Ronnie on this config, kept while none runs (the
/// next one to start takes them).
fn notes_inbox() -> Option<PathBuf> {
    crate::config::config_dir().map(|d| d.join("notes-inbox"))
}

const NOTE_USAGE: &str = "Usage: ronnie note [--folder <name>] [file]      a new note\n       ronnie note --edit <id> [file]               a note's text replaced\n       ronnie note --append <id> [file]             added at a note's end\n(Markdown from the file, else from stdin; ids: `ronnie notes`)";

/// `ronnie note [--folder <name> | --edit <id> | --append <id>] [file]`: the note's Markdown from
/// the file, or stdin; a new note, or an existing one changed.
pub fn run_note() -> Result<(), String> {
    let mut args = std::env::args().skip(2);
    let (mut folder, mut file, mut edit, mut append) = (None, None, None, false);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--folder" => folder = Some(args.next().ok_or("--folder: which folder?")?),
            "--edit" | "--append" => {
                append = arg == "--append";
                edit = Some(crate::drive::note_id(&args.next().ok_or(format!("{arg}: which note? (its id: `ronnie notes`)"))?)?);
            }
            _ if arg.starts_with('-') && arg != "-" => return Err(format!("unknown option {arg}\n{NOTE_USAGE}")),
            _ => file = Some(arg),
        }
    }
    if edit.is_some() && folder.is_some() {
        return Err(format!("--folder is for a new note\n{NOTE_USAGE}"));
    }
    let text = match file.filter(|f| f != "-") {
        Some(file) => std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?,
        None => {
            let mut text = String::new();
            std::io::stdin().take(4 << 20).read_to_string(&mut text).map_err(|e| e.to_string())?;
            text
        }
    };
    let text = text.trim().to_owned();
    if text.is_empty() {
        return Err("empty note".into());
    }
    let changed = edit.is_some();
    let note = NewNote { text, folder: folder.map(|f| f.trim().to_owned()).filter(|f| !f.is_empty()), edit, append };
    let dir = notes_inbox().ok_or("no config folder")?;
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let json = serde_json::to_string(&note).map_err(|e| e.to_string())?;
    write_atomic(&dir.join(format!("{nanos}-{}.json", std::process::id())), &json).map_err(|e| e.to_string())?;
    if changed {
        println!("Change left for Ronnie (it makes it within a second, or when it next starts).");
    } else {
        println!("Note left for Ronnie (it adds it within a second, or when it next starts).");
    }
    Ok(())
}

/// Watches the notes' inbox (once a second): the notes left go to `queue`, oldest first, and the
/// window is redrawn. A note is taken by the Ronnie that removes its file.
pub fn watch_notes(ctx: crate::waker::Waker, queue: std::sync::Arc<std::sync::Mutex<Vec<NewNote>>>) {
    let Some(dir) = notes_inbox() else { return };
    let _ = std::thread::Builder::new().name("notes-inbox".into()).spawn(move || {
        loop {
            let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
            paths.sort();
            let mut notes = Vec::new();
            for path in paths {
                let note = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<NewNote>(&t).ok());
                if std::fs::remove_file(&path).is_ok()
                    && let Some(note) = note
                {
                    notes.push(note);
                }
            }
            if !notes.is_empty() {
                queue.lock().unwrap().extend(notes);
                ctx.request_repaint();
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
}

/// Ronnie's own status line: the model, the context used, and the plan's usage.
fn status_text(status: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(model) = status.pointer("/model/display_name").and_then(Value::as_str) {
        parts.push(model.to_owned());
    }
    if let Some(ctx) = status.pointer("/context_window/used_percentage").and_then(Value::as_f64) {
        parts.push(format!("ctx {ctx:.0} %"));
    }
    if let Some(usage) = Usage::from_status(status, now()) {
        parts.push(usage_text(&usage, now()));
    }
    parts.join(" · ")
}

/// "5 h 23 % · 7 j 41 %".
pub fn usage_text(usage: &Usage, now: i64) -> String {
    usage_line(usage, now, 0)
}

/// The same, each percentage on three places (spaces before): in a monospace font, the badge of
/// the pane bar keeps its width from 0 to 100 %.
pub fn usage_text_fixed(usage: &Usage, now: i64) -> String {
    usage_line(usage, now, 3)
}

fn usage_line(usage: &Usage, now: i64, width: usize) -> String {
    let mut parts = Vec::new();
    if let Some(w) = usage.five_hour {
        parts.push(format!("5 h {:>width$.0} %", w.used_now(now)));
    }
    if let Some(w) = usage.seven_day {
        parts.push(format!("7 j {:>width$.0} %", w.used_now(now)));
    }
    parts.join(" · ")
}

/// Claude Code runs in the foreground (`claude`, or its native build's version-named binary).
/// What to type at a pane's prompt: Claude Code, taking up conversation `id` if any, with another
/// account's folder (`root`) when it is in one.
pub fn launch_command(id: Option<&str>, root: Option<&Path>) -> String {
    let claude = match id {
        // --chrome: it can drive the browser (Claude in Chrome).
        Some(id) => format!("claude --chrome --resume {id}"),
        None => "claude --chrome".to_owned(),
    };
    let Some(root) = root else { return format!("{claude}\r") };
    let root = root.to_string_lossy();
    if cfg!(windows) {
        format!("$env:CLAUDE_CONFIG_DIR='{}'; {claude}; Remove-Item Env:CLAUDE_CONFIG_DIR\r", root.replace('\'', "''"))
    } else {
        format!("CLAUDE_CONFIG_DIR='{}' {claude}\r", root.replace('\'', "'\\''"))
    }
}

pub fn is_claude(program: &str) -> bool {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program).trim_end_matches(".exe");
    name.eq_ignore_ascii_case("claude") || (name.split('.').count() == 3 && name.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())))
}

/// A conversation Claude Code held in a folder, to take up again (`claude --resume <id>`).
#[derive(Clone, Debug)]
pub struct Session {
    pub id: String,
    pub title: String,
    /// Last written to, in seconds since the epoch.
    pub modified: i64,
    /// Where it is kept, as for `sessions`: None, this machine's Claude Code; else another account's
    /// folder (`~/.claude-pro`), or those brought back from a server.
    pub root: Option<PathBuf>,
}

/// Every Claude Code account on this computer: the one Ronnie runs with first (its folder:
/// `CLAUDE_CONFIG_DIR`, otherwise `~/.claude`), then the other `~/.claude*` folders holding
/// conversations (`~/.claude-pro`: another account, used with its own `CLAUDE_CONFIG_DIR`).
pub fn account_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = config_dir().into_iter().collect();
    if let Some(home) = directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf())
        && let Ok(entries) = std::fs::read_dir(home)
    {
        let mut others: Vec<PathBuf> = entries.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".claude")).map(|e| e.path()).filter(|p| p.join("projects").is_dir()).collect();
        others.sort();
        dirs.extend(others);
    }
    let key = |d: &Path| d.canonicalize().unwrap_or_else(|_| d.to_path_buf());
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|d| seen.insert(key(d)));
    dirs
}

/// Where this computer's conversations are kept, as `sessions` takes it: None for the account Ronnie
/// runs with, then each other account's folder.
pub fn local_roots() -> Vec<Option<PathBuf>> {
    std::iter::once(None).chain(account_dirs().into_iter().skip(1).map(Some)).collect()
}

/// The folder of the account named `wanted` among `dirs` (`account_dirs`); None when it is empty or gone.
fn account_named(dirs: &[PathBuf], wanted: &str) -> Option<PathBuf> {
    dirs.iter().find(|d| !wanted.is_empty() && account_label(d) == wanted).cloned()
}

/// Has `cmd` (Claude Code) run with the account chosen in the settings (`Settings::claude_account`),
/// read from their file: Ronnie started by the browser for its extension follows it too.
pub fn use_chosen_account(cmd: &mut std::process::Command) {
    let Some(path) = crate::config::config_dir().map(|d| d.join("config.json")) else { return };
    let Some(settings) = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return };
    let Some(dir) = settings["claude_account"].as_str().and_then(|wanted| account_named(&account_dirs(), wanted)) else { return };
    // The usual folder goes without the variable: with it, Claude Code looks for its login elsewhere.
    if directories::BaseDirs::new().is_some_and(|b| b.home_dir().join(".claude") == dir) {
        cmd.env_remove("CLAUDE_CONFIG_DIR");
    } else {
        cmd.env("CLAUDE_CONFIG_DIR", dir);
    }
}

/// An account's short name, from its folder: "claude-pro" for `~/.claude-pro`.
pub fn account_label(dir: &Path) -> String {
    dir.file_name().map(|n| n.to_string_lossy().trim_start_matches('.').to_owned()).unwrap_or_default()
}

/// Where Claude Code keeps the conversations held in `dir`: a folder named after its path, every
/// character but letters and digits made a "-", in the `projects` of `root` (None: this machine's
/// Claude Code; else those brought back from a server, see `app::sshclaude`).
fn sessions_folder(root: Option<&Path>, dir: &Path) -> Option<PathBuf> {
    let name: String = dir.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let root = match root {
        Some(root) => root.to_path_buf(),
        None => config_dir()?,
    };
    Some(root.join("projects").join(name))
}

/// The conversations held in `dir`: one file each.
fn session_files(root: Option<&Path>, dir: &Path) -> Vec<PathBuf> {
    let Some(folder) = sessions_folder(root, dir) else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "jsonl") && p.is_file()).collect()
}

/// Claude Code held conversations in `dir` (quick: they aren't read).
pub fn has_sessions(root: Option<&Path>, dir: &Path) -> bool {
    !session_files(root, dir).is_empty()
}

/// Each conversation read, with when its file changed: read again only once it changed.
type SessionCache = std::collections::HashMap<PathBuf, (std::time::SystemTime, Option<Session>)>;
static SESSIONS: std::sync::Mutex<Option<SessionCache>> = std::sync::Mutex::new(None);

/// The conversations held in `dir`, the latest first (those where nothing was asked left out).
pub fn sessions(root: Option<&Path>, dir: &Path) -> Vec<Session> {
    let mut list = Vec::new();
    for path in session_files(root, dir) {
        let Ok(changed) = path.metadata().and_then(|m| m.modified()) else { continue };
        let cached = SESSIONS.lock().ok().and_then(|c| c.as_ref()?.get(&path).filter(|(at, _)| *at == changed).map(|(_, s)| s.clone()));
        let session = match cached {
            Some(session) => session,
            None => {
                let session = read_session(&path, changed);
                if let Ok(mut cache) = SESSIONS.lock() {
                    cache.get_or_insert_with(Default::default).insert(path.clone(), (changed, session.clone()));
                }
                session
            }
        };
        list.extend(session.map(|s| Session { root: root.map(Path::to_path_buf), ..s }));
    }
    list.sort_by_key(|s| std::cmp::Reverse(s.modified));
    list
}

/// Conversation `id` held in `dir`: its file, and its folder (its agents' work, its tools' output…).
fn session_paths(root: Option<&Path>, dir: &Path, id: &str) -> std::io::Result<(PathBuf, PathBuf)> {
    // A name made of a uuid's characters: nothing outside the folder.
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a conversation"));
    }
    let folder = sessions_folder(root, dir).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no home folder"))?;
    Ok((folder.join(format!("{id}.jsonl")), folder.join(id)))
}

/// The file of conversation `id`.
pub fn session_file(root: Option<&Path>, dir: &Path, id: &str) -> std::io::Result<PathBuf> {
    Ok(session_paths(root, dir, id)?.0)
}

/// Renames conversation `id`, as /rename does: a title line added at its end.
pub fn rename_session(root: Option<&Path>, dir: &Path, id: &str, title: &str) -> std::io::Result<()> {
    let (file, _) = session_paths(root, dir, id)?;
    let mut file = std::fs::OpenOptions::new().append(true).open(file)?;
    writeln!(file, "{}", json!({ "type": "custom-title", "customTitle": title, "sessionId": id }))
}

/// Deletes conversation `id`, for good.
pub fn delete_session(root: Option<&Path>, dir: &Path, id: &str) -> std::io::Result<()> {
    let (file, folder) = session_paths(root, dir, id)?;
    std::fs::remove_file(file)?;
    match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// A conversation's title: the one given (/rename), else Claude Code's, else the last request.
fn read_session(path: &Path, changed: std::time::SystemTime) -> Option<Session> {
    use std::io::Seek;
    // Claude Code writes its titles again as the conversation goes on: the file's end is enough, but
    // for a long answer at the end.
    const TAIL: u64 = 512 * 1024;
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut bytes = Vec::new();
    if len > TAIL {
        file.seek(std::io::SeekFrom::Start(len - TAIL)).ok()?;
    }
    file.read_to_end(&mut bytes).ok()?;
    let mut title = session_title(&String::from_utf8_lossy(&bytes));
    if title.is_none() && len > TAIL {
        title = session_title(&String::from_utf8_lossy(&std::fs::read(path).ok()?));
    }
    let modified = changed.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    Some(Session { id: path.file_stem()?.to_string_lossy().into_owned(), title: title?, modified, root: None })
}

/// The title found in these lines of a conversation (the last of each kind), on one line.
fn session_title(text: &str) -> Option<String> {
    let kinds = [("custom-title", "customTitle"), ("ai-title", "aiTitle"), ("last-prompt", "lastPrompt")];
    let mut found: [Option<String>; 3] = Default::default();
    for line in text.lines() {
        // Unescaped quotes: not a request quoting it.
        let Some(k) = kinds.iter().position(|(kind, _)| line.contains(&format!("\"type\":\"{kind}\""))) else { continue };
        // The first line of the file's end may be cut: not read.
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if v.get("type").and_then(Value::as_str) != Some(kinds[k].0) {
            continue;
        }
        let text = v.get(kinds[k].1).and_then(Value::as_str).and_then(|t| t.lines().map(str::trim).find(|l| !l.is_empty()));
        if let Some(text) = text {
            found[k] = Some(text.to_owned());
        }
    }
    found.into_iter().flatten().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_account_chosen() {
        let dirs = [PathBuf::from("/home/me/.claude"), PathBuf::from("/home/me/.claude-pro")];
        assert_eq!(account_named(&dirs, "claude-pro"), Some(dirs[1].clone()));
        assert_eq!(account_named(&dirs, "claude"), Some(dirs[0].clone()));
        assert_eq!(account_named(&dirs, ""), None);
        assert_eq!(account_named(&dirs, "claude-gone"), None);
    }

    #[test]
    fn reads_the_status_line_input() {
        let status = json!({
            "model": { "display_name": "Opus" },
            "context_window": { "used_percentage": 12.4 },
            "rate_limits": { "five_hour": { "used_percentage": 23.5, "resets_at": 2000 }, "seven_day": { "used_percentage": 41.2, "resets_at": 9000 } },
        });
        let usage = Usage::from_status(&status, 1000).unwrap();
        assert_eq!(usage.five_hour, Some(Window { used_percentage: 23.5, resets_at: 2000 }));
        assert_eq!(usage_text(&usage, 1000), "5 h 24 % · 7 j 41 %");
        // Past its reset: nothing used yet in the new window.
        assert_eq!(usage_text(&usage, 5000), "5 h 0 % · 7 j 41 %");
        assert_eq!(usage_text_fixed(&usage, 5000), "5 h   0 % · 7 j  41 %");
        assert!(Usage::from_status(&json!({ "model": {} }), 1000).is_none());
        assert!(status_text(&status).starts_with("Opus · ctx 12 % · 5 h"));
        assert!(is_claude("claude") && is_claude("2.1.286") && !is_claude("node") && !is_claude("vim"));
        assert!(is_ours(Some(&json!({ "type": "command", "command": "/Applications/Ronnie.app/Contents/MacOS/ronnie claude-statusline" }))));
        assert!(!is_ours(Some(&json!({ "type": "command", "command": "~/bin/status.sh" }))));
    }

    #[test]
    fn keeps_the_latest_usage() {
        let w = |used_percentage: f32, resets_at: i64| Some(Window { used_percentage, resets_at });
        let usage = |five_hour, seven_day, updated| Usage { five_hour, seven_day, updated, sessions: Default::default(), panes: Default::default() };
        let kept = usage(w(40.0, 18000), w(100.0, 600000), 10).merged(None, Some("a"), None);
        // Another session answering after the week's limit was reset early: its lower figure wins.
        let after = usage(w(42.0, 18000), w(15.0, 600000), 20).merged(Some(&kept), Some("b"), None);
        assert_eq!((after.five_hour, after.seven_day), (w(42.0, 18000), w(15.0, 600000)));
        // The first session, idle, telling its old figures again: nothing changes.
        let repeat = usage(w(40.0, 18000), w(100.0, 600000), 80).merged(Some(&after), Some("a"), None);
        assert_eq!((repeat.five_hour, repeat.seven_day), (w(42.0, 18000), w(15.0, 600000)));
        // That session answering again: its new figures.
        let again = usage(w(45.0, 18000), w(16.0, 600030), 90).merged(Some(&repeat), Some("a"), None);
        assert_eq!(again.seven_day, w(16.0, 600030));
        // A session still telling the window before: the later one kept.
        let old = usage(w(90.0, 0), w(16.0, 600000), 95).merged(Some(&again), Some("c"), None);
        assert_eq!(old.five_hour, w(45.0, 18000));
        // A new window, told by a repeat: taken.
        let next = usage(w(3.0, 36000), None, 100).merged(Some(&again), Some("a"), None);
        assert_eq!((next.five_hour, next.seven_day), (w(3.0, 36000), w(16.0, 600030)));
        assert_eq!(usage(w(3.0, 36000), None, 0).merged(None, None, None).five_hour, w(3.0, 36000));
    }

    #[test]
    fn each_pane_shows_its_account() {
        let w = |used_percentage: f32, resets_at: i64| Some(Window { used_percentage, resets_at });
        let usage = |five_hour, seven_day, updated| Usage { five_hour, seven_day, updated, ..Default::default() };
        let perso = usage(w(10.0, 18000), None, 100).merged(None, Some("a"), Some("p1"));
        let pro = usage(w(70.0, 18000), None, 200).merged(None, Some("b"), Some("p2"));
        let usages = vec![(None, perso.clone()), (Some("claude-pro".to_owned()), pro.clone())];
        assert_eq!(usage_for_pane(&usages, Some("p1")), Some(&perso));
        assert_eq!(usage_for_pane(&usages, Some("p2")), Some(&pro));
        // Nothing told from the pane yet: the usual account.
        assert_eq!(usage_for_pane(&usages, Some("p3")), Some(&perso));
        // The pane changed account: the latest told wins.
        let perso = usage(w(11.0, 18000), None, 300).merged(Some(&perso), Some("c"), Some("p2"));
        let usages = vec![(None, perso.clone()), (Some("claude-pro".to_owned()), pro)];
        assert_eq!(usage_for_pane(&usages, Some("p2")), Some(&perso));
    }

    #[test]
    fn reads_the_hooks_input() {
        let stop = json!({ "hook_event_name": "Stop", "last_assistant_message": "\n  C'est fait : les tests passent.\nDétails…" });
        assert_eq!(Event::from_hook(&stop, "p"), Some(Event { pane: "p".into(), waiting: false, message: Some("C'est fait : les tests passent.".into()) }));
        let ask = json!({ "hook_event_name": "Notification", "notification_type": "permission_prompt", "message": "Claude needs your permission to use Bash" });
        assert!(Event::from_hook(&ask, "p").is_some_and(|e| e.waiting));
        // Idle for a minute after its answer: already told by Stop.
        assert!(Event::from_hook(&json!({ "hook_event_name": "Notification", "notification_type": "idle_prompt" }), "p").is_none());
        assert!(Event::from_hook(&json!({ "hook_event_name": "Stop" }), "p").is_some_and(|e| e.message.is_none()));
    }

    #[test]
    fn keeps_the_users_hooks() {
        let mut settings = json!({
            "hooks": {
                "Stop": [{ "hooks": [{ "type": "command", "command": "/x/ronnie claude-hook" }, { "type": "command", "command": "say done" }] }],
                "Notification": [{ "matcher": "permission_prompt", "hooks": [{ "type": "command", "command": "'/a b/ronnie' claude-hook" }] }],
            },
            "model": "opus",
        });
        let Value::Object(map) = &mut settings else { unreachable!() };
        strip_hooks(map);
        assert_eq!(settings, json!({ "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "say done" }] }] }, "model": "opus" }));
        assert_eq!(wanted_hooks(false, true, false), vec![("SessionStart", None)]);
        assert_eq!(wanted_hooks(true, false, false).len(), 2);
        assert_eq!(wanted_hooks(false, false, true), vec![("SessionStart", None), ("UserPromptSubmit", None)]);
    }

    #[test]
    fn tells_claude_about_ronnie() {
        let installed = [("v22.11.0".to_owned(), PathBuf::from("/r/node/versions/v22.11.0/bin")), ("v18.20.4".to_owned(), PathBuf::from("/r/node/versions/v18.20.4/bin"))];
        let text = context(None, Some("/r/node/versions/v22.11.0/bin"), &installed);
        assert!(text.contains("127.0.0.1:1025"));
        assert!(text.contains("This pane's Node.js: v22.11.0 (Ronnie's)."));
        assert!(text.contains("v18.20.4 (/r/node/versions/v18.20.4/bin)"));
        assert!(text.contains("mail catcher is stopped"));
        let text = context(None, None, &[]);
        assert!(text.contains("no Node.js version of Ronnie's") && text.contains("No Node.js version installed"));
        let mut host = crate::ssh::SshHost::new();
        (host.host, host.user, host.port, host.jump) = ("example.org".into(), Some("deploy".into()), Some(2222), Some("bastion".into()));
        assert_eq!(ssh_line(&host), "`ssh -o BatchMode=yes -p 2222 -J bastion deploy@example.org`");
        host.auth = Some(crate::ssh::SshAuth::Password);
        assert_eq!(ssh_line(&host), "deploy@example.org:2222 (password: through the user)");
        (host.auth, host.identity_file, host.password_saved, host.jump) = (Some(crate::ssh::SshAuth::Key), Some("/k/id".into()), true, None);
        assert_eq!(ssh_line(&host), "`ssh -o BatchMode=yes -p 2222 -i /k/id -o IdentitiesOnly=yes deploy@example.org` (key with a passphrase: works when it is loaded in ssh-agent, else through the user)");
        assert_eq!(shell_word("/a b/it's"), "'/a b/it'\\''s'");
    }

    #[test]
    fn titles_conversations() {
        let lines = [
            r#"{"type":"user","message":{"content":"a \"type\":\"custom-title\" quoted"}}"#,
            r#"{"type":"last-prompt","lastPrompt":"\n  fix the menu\nplease"}"#,
            r#"{"type":"ai-title","aiTitle":"Menu"}"#,
            r#"{"type":"ai-title","aiTitle":"Right-click menu"}"#,
        ];
        assert_eq!(session_title(&lines[..2].join("\n")).as_deref(), Some("fix the menu"));
        assert_eq!(session_title(&lines.join("\n")).as_deref(), Some("Right-click menu"));
        let renamed = format!("{}\n{}", lines.join("\n"), r#"{"type":"custom-title","customTitle":"Mine"}"#);
        assert_eq!(session_title(&renamed).as_deref(), Some("Mine"));
        assert_eq!(session_title(lines[0]), None);
    }
}
