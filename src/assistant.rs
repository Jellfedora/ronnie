//! The Claude of the dock: a conversation with Claude Code, for any question or an action on the
//! computer, in a popup of the window (`ui::shell::assistant`).
//!
//! Claude Code runs in print mode, fed and read as JSON lines (`--input-format stream-json
//! --output-format stream-json`): one process per conversation, kept between its messages. Its auto
//! mode decides what it may do by itself. Its conversations are kept by Claude Code, in the account
//! chosen (`CLAUDE_CONFIG_DIR`), as for a folder of their own (`folder`): the history lists them,
//! one is taken up again with `--resume`.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};

use serde_json::{Value, json};

/// One thing of a conversation, as shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// What the user asked.
    User(String),
    /// What Claude answered (Markdown).
    Text(String),
    /// What Claude did: the tool, and what on (a command, a file…), shortly; then in full, unfolded.
    Tool(Tool),
    /// The files sent with the user's message (images shown, any opened on a click).
    Files(Vec<PathBuf>),
}

/// How a message tells Claude its files: this line, then one path a line after a dash.
const FILES_LINES: [&str; 2] = ["Fichiers joints (lis-les) :", "Attached files (read them):"];

/// A message as sent, and the files it told Claude of (taken out of its text, to show them apart).
pub fn split_files(text: &str) -> (String, Vec<PathBuf>) {
    let Some(at) = FILES_LINES.iter().filter_map(|l| text.find(&format!("\n{l}\n")).map(|at| (at, l.len() + 2))).min() else {
        return (text.to_owned(), Vec::new());
    };
    let files = text[at.0 + at.1..].lines().filter_map(|l| l.strip_prefix("- ")).map(PathBuf::from).collect();
    (text[..at.0].trim_end().to_owned(), files)
}
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    /// Its id, to find its result.
    pub id: String,
    /// Shortly: the tool and what on.
    pub label: String,
    /// In full: the command, or what the tool was given.
    pub input: String,
    /// What it gave back (cut when long), and whether it failed; None until it ends.
    pub output: Option<(String, bool)>,
}

/// What Claude Code tells, read from its output.
#[derive(Debug)]
pub enum Event {
    /// The conversation's id (to take it up again).
    Session(String),
    /// An answer starts.
    TextStart,
    /// More of the answer.
    Delta(String),
    /// A tool used.
    Tool(Tool),
    /// A tool's result: its id, what it gave back, whether it failed.
    ToolResult(String, String, bool),
    /// The answer is done; or failed, why.
    Done(Option<String>),
    /// The process ended (what it said last on its error output).
    Ended(String),
}

/// Where the conversations are held: a folder of Ronnie's of their own, so that none mixes with
/// those of the panes.
pub fn folder() -> Option<PathBuf> {
    let dir = crate::config::config_dir()?.join("assistant");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// The conversations of every account (`roots`, as `claude::local_roots`), the latest first.
pub fn history(roots: &[Option<PathBuf>]) -> Vec<crate::claude::Session> {
    let Some(dir) = folder() else { return Vec::new() };
    let mut list: Vec<crate::claude::Session> = roots.iter().flat_map(|root| crate::claude::sessions(root.as_deref(), &dir)).collect();
    list.sort_by_key(|s| std::cmp::Reverse(s.modified));
    let mut seen = std::collections::HashSet::new();
    list.retain(|s| seen.insert(s.id.clone()));
    list
}

/// The account's folder (None: the one Ronnie runs with).
fn account_root(root: Option<&Path>) -> Option<PathBuf> {
    root.map(Path::to_path_buf).or_else(crate::claude::config_dir)
}

/// Conversation `id`'s file in account `root`.
fn session_file(root: Option<&Path>, id: &str) -> Option<PathBuf> {
    let dir = folder()?;
    let name: String = dir.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    Some(account_root(root)?.join("projects").join(name).join(format!("{id}.jsonl")))
}

/// Where the files sent to Claude are kept (picked, or images pasted): in its working folder, so
/// that it reads them without asking.
pub fn attachments_dir() -> Option<PathBuf> {
    folder().map(|d| d.join("pieces-jointes"))
}

/// What conversation `id` said, read again from its file.
pub fn transcript(root: Option<&Path>, id: &str) -> Vec<Item> {
    let Some(text) = session_file(root, id).and_then(|p| std::fs::read_to_string(p).ok()) else { return Vec::new() };
    let mut items = Vec::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if v.get("isMeta").and_then(Value::as_bool) == Some(true) || v.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let content = &v["message"]["content"];
        match v.get("type").and_then(Value::as_str) {
            Some("user") => {
                let text = match content {
                    Value::String(s) => Some(s.clone()),
                    Value::Array(blocks) => {
                        let texts: Vec<&str> = blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
                        (!texts.is_empty()).then(|| texts.join("\n"))
                    }
                    _ => None,
                };
                for (id, out, failed) in tool_results(content) {
                    if let Some(Item::Tool(tool)) = items.iter_mut().rev().find(|i| matches!(i, Item::Tool(t) if t.id == id)) {
                        tool.output = Some((out, failed));
                    }
                }
                // What Claude Code adds itself (its reminders, a command's output) is not shown.
                if let Some(text) = text.filter(|t| !t.trim().is_empty() && !t.trim_start().starts_with('<')) {
                    let (text, files) = split_files(&format!("\n{text}"));
                    if !text.trim().is_empty() {
                        items.push(Item::User(text.trim_start().to_owned()));
                    }
                    if !files.is_empty() {
                        items.push(Item::Files(files));
                    }
                }
            }
            Some("assistant") => {
                for block in content.as_array().into_iter().flatten() {
                    match block["type"].as_str() {
                        Some("text") => {
                            if let Some(t) = block["text"].as_str().filter(|t| !t.trim().is_empty()) {
                                items.push(Item::Text(t.to_owned()));
                            }
                        }
                        Some("tool_use") => items.push(Item::Tool(tool_of(block))),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    items
}

/// A tool used: said shortly, and in full.
fn tool_of(block: &Value) -> Tool {
    let input = &block["input"];
    let full = match input["command"].as_str() {
        Some(command) => command.to_owned(),
        None => serde_json::to_string_pretty(input).unwrap_or_default(),
    };
    Tool { id: block["id"].as_str().unwrap_or_default().to_owned(), label: tool_label(block), input: cut(&full), output: None }
}

/// The results of the tools a user message carries: (id, what it gave back, failed).
fn tool_results(content: &Value) -> Vec<(String, String, bool)> {
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["type"] == "tool_result")
        .map(|b| {
            let text = match &b["content"] {
                Value::String(s) => s.clone(),
                Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
                _ => String::new(),
            };
            (b["tool_use_id"].as_str().unwrap_or_default().to_owned(), cut(&text), b["is_error"].as_bool() == Some(true))
        })
        .collect()
}

/// A long text cut: its first lines, at most so many characters, then how much was left out.
fn cut(text: &str) -> String {
    const LINES: usize = 40;
    const CHARS: usize = 4000;
    let text = text.trim_end();
    let lines: Vec<&str> = text.lines().collect();
    let mut out: String = lines.iter().take(LINES).copied().collect::<Vec<_>>().join("\n");
    if out.chars().count() > CHARS {
        out = out.chars().take(CHARS).collect();
    }
    if lines.len() > LINES || out.len() < text.len() {
        out.push_str(&format!("\n… ({} lignes)", lines.len()));
    }
    out
}

/// A tool used, said shortly: its name and what it worked on.
fn tool_label(block: &Value) -> String {
    let name = block["name"].as_str().unwrap_or("?");
    let input = &block["input"];
    // A command's own description first ("Search the 90s songs"): the command itself can say little.
    let on = ["description", "file_path", "path", "url", "query", "pattern", "command"].iter().find_map(|k| input[*k].as_str().filter(|s| !s.trim().is_empty()));
    let label = match on {
        Some(on) => format!("{name} · {}", on.lines().next().unwrap_or("")),
        None => name.to_owned(),
    };
    if label.chars().count() > 140 { format!("{}…", label.chars().take(140).collect::<String>()) } else { label }
}

/// A conversation going on: Claude Code's process, waiting for the user's messages.
pub struct Chat {
    child: Child,
    stdin: ChildStdin,
    events: Receiver<Event>,
}

impl Drop for Chat {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Chat {
    /// Claude Code started for account `root` (None: the one Ronnie runs with), taking up conversation
    /// `resume`. `lang`: the language answered in when the user's doesn't say.
    pub fn start(root: Option<&Path>, resume: Option<&str>, lang: crate::i18n::Lang) -> std::io::Result<Chat> {
        let dir = folder().ok_or_else(|| std::io::Error::other("no folder"))?;
        let home = directories::BaseDirs::new().map(|b| b.home_dir().to_string_lossy().into_owned()).unwrap_or_default();
        let language = match lang {
            crate::i18n::Lang::Fr => "French",
            crate::i18n::Lang::En => "English",
        };
        let system = format!(
            "You are the assistant of Ronnie (the user's terminal app), opened from its dock: the user asks you \
             anything, a question or something to do on their computer ({os}, home folder {home}). Your working \
             folder is only where Ronnie keeps these conversations: work on the user's files with full paths. \
             Ronnie itself is driven with `{ronnie}`: its music (`{music}`: search the user's music server, \
             play songs, a queue of songs asked for (\"une file de chansons Disney\": search, pick, play them at \
             once), playlists, pause, next, volume…), its notes, panes, SSH servers… (`{help}` lists every command). \
             Answer briefly, in the user's language ({language} unless they write in another), in Markdown. Your answers show in a narrow popup (about 450 points wide): never a table, a list instead \
             (one item a line, its details after a dash); no wide code blocks either.",
            os = std::env::consts::OS,
            ronnie = crate::claude::ronnie_command("").trim_end(),
            music = crate::claude::ronnie_command("music help"),
            help = crate::claude::ronnie_command("help"),
        );
        let mut cmd = Command::new(crate::recap::claude_program());
        cmd.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--permission-mode", "auto", "--append-system-prompt", &system]);
        if let Some(id) = resume {
            cmd.args(["--resume", id]);
        }
        if let Some(root) = root {
            cmd.env("CLAUDE_CONFIG_DIR", root);
        }
        // Not a pane's, but driving this Ronnie (`ronnie music`…) as one does: what it asks reaches it.
        cmd.envs(crate::claude::pane_env("assistant"));
        cmd.current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take().ok_or_else(|| std::io::Error::other("no input"))?;
        let stdout = child.stdout.take().ok_or_else(|| std::io::Error::other("no output"))?;
        let stderr = child.stderr.take();
        let (tx, events) = channel();
        // What it says on its error output, the last line kept for the end.
        let last_error = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        if let Some(stderr) = stderr {
            let last = last_error.clone();
            std::thread::spawn(move || {
                for line in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
                    if !line.trim().is_empty()
                        && let Ok(mut l) = last.lock()
                    {
                        *l = line;
                    }
                }
            });
        }
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
                for event in read_line(&line) {
                    if tx.send(event).is_err() {
                        return;
                    }
                }
            }
            // The error output read to its end first.
            std::thread::sleep(std::time::Duration::from_millis(100));
            let last = last_error.lock().map(|l| l.clone()).unwrap_or_default();
            let _ = tx.send(Event::Ended(last));
        });
        Ok(Chat { child, stdin, events })
    }

    /// The user's message sent.
    pub fn send(&mut self, text: &str) -> std::io::Result<()> {
        let line = json!({"type": "user", "message": {"role": "user", "content": text}});
        writeln!(self.stdin, "{line}")?;
        self.stdin.flush()
    }

    /// What it told since last asked.
    pub fn poll(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }
}

/// The events of one line of Claude Code's output.
fn read_line(line: &str) -> Vec<Event> {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return Vec::new() };
    let mut out = Vec::new();
    match v["type"].as_str() {
        Some("system") if v["subtype"] == "init" => {
            if let Some(id) = v["session_id"].as_str() {
                out.push(Event::Session(id.to_owned()));
            }
        }
        Some("stream_event") => {
            let e = &v["event"];
            // Only the answer's own (not a sub-agent's).
            if !v["parent_tool_use_id"].is_null() {
                return out;
            }
            match e["type"].as_str() {
                Some("content_block_start") if e["content_block"]["type"] == "text" => out.push(Event::TextStart),
                Some("content_block_delta") if e["delta"]["type"] == "text_delta" => {
                    if let Some(t) = e["delta"]["text"].as_str() {
                        out.push(Event::Delta(t.to_owned()));
                    }
                }
                _ => {}
            }
        }
        Some("assistant") if v["parent_tool_use_id"].is_null() => {
            for block in v["message"]["content"].as_array().into_iter().flatten() {
                if block["type"] == "tool_use" {
                    out.push(Event::Tool(tool_of(block)));
                }
            }
        }
        Some("user") if v["parent_tool_use_id"].is_null() => {
            for (id, text, failed) in tool_results(&v["message"]["content"]) {
                out.push(Event::ToolResult(id, text, failed));
            }
        }
        Some("result") => {
            let failed = v["is_error"].as_bool() == Some(true) || v["subtype"].as_str().is_some_and(|s| s != "success");
            let why = failed.then(|| v["result"].as_str().or(v["subtype"].as_str()).unwrap_or("error").to_owned());
            out.push(Event::Done(why));
        }
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_told_apart_from_the_text() {
        let (text, files) = split_files("Regarde ça\n\nFichiers joints (lis-les) :\n- /a/image.png\n- /a/doc.pdf\n");
        assert_eq!(text, "Regarde ça");
        assert_eq!(files, vec![PathBuf::from("/a/image.png"), PathBuf::from("/a/doc.pdf")]);
        let (text, files) = split_files("\nAttached files (read them):\n- /b.txt\n");
        assert_eq!((text.as_str(), files), ("", vec![PathBuf::from("/b.txt")]));
        assert_eq!(split_files("rien").1, Vec::<PathBuf>::new());
    }

    #[test]
    fn reads_the_stream() {
        let start = r#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}},"parent_tool_use_id":null}"#;
        assert!(matches!(read_line(start).as_slice(), [Event::TextStart]));
        let delta = r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Il est"}},"parent_tool_use_id":null}"#;
        assert!(matches!(read_line(delta).as_slice(), [Event::Delta(t)] if t == "Il est"));
        let tool = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"date","description":"Show the date"}}]},"parent_tool_use_id":null}"#;
        assert!(matches!(read_line(tool).as_slice(), [Event::Tool(t)] if t.label == "Bash · Show the date" && t.input == "date"));
        let result = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"jeu. 4 déc."}]},"parent_tool_use_id":null}"#;
        assert!(matches!(read_line(result).as_slice(), [Event::ToolResult(id, out, false)] if id == "t1" && out == "jeu. 4 déc."));
        let done = r#"{"type":"result","subtype":"success","is_error":false,"result":"ok"}"#;
        assert!(matches!(read_line(done).as_slice(), [Event::Done(None)]));
        let init = r#"{"type":"system","subtype":"init","session_id":"abc"}"#;
        assert!(matches!(read_line(init).as_slice(), [Event::Session(id)] if id == "abc"));
    }
}
