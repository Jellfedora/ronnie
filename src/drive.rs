//! Ronnie driven by Claude: commands Claude runs in a pane (`ronnie panes`, `ronnie run`, `ronnie
//! mails`…). Those reading what Ronnie keeps on disk (notes, mails caught) answer by themselves; the
//! others ask the Ronnie whose pane they run in: an `.ask` file left in its events folder (see
//! `claude::pane_env`), answered in `answers/<id>.json` beside, which the command waits for and prints.
//! What would change the user's view is only proposed (a notice to accept), never done.

use std::io::Read as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// What Claude asks the Ronnie it runs in. Panes are named by their number (`ronnie panes`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum Ask {
    /// The windows, tabs, panes and profiles.
    Panes,
    /// A file in the editor beside the terminals (of the asking pane's tab), proposed.
    Open { path: PathBuf },
    /// A pane split off the asking one (or off pane `into`, in any tab), running `command`.
    Run {
        command: String,
        cwd: Option<PathBuf>,
        down: bool,
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        into: Option<u64>,
    },
    /// A new tab, in the background.
    Tab { cwd: Option<PathBuf>, command: Option<String>, name: Option<String> },
    /// A line typed in a pane, then Return.
    Type { pane: u64, text: String },
    /// Keys sent to a pane as they are (Ctrl+C, Escape, arrows, text without Return…).
    Keys { pane: u64, text: String },
    Cd { pane: u64, dir: PathBuf },
    /// The last lines a pane shows.
    Output { pane: u64, lines: usize },
    /// The Node.js version of a pane (None: the system's).
    Node { pane: u64, version: Option<String> },
    NodeInstall { version: String },
    /// The PHP projects ("My PHP projects"): each one's state, address, settings.
    Projects,
    /// A new PHP project: its folder made in the folder of the projects.
    ProjectNew { name: String, settings: ProjectSettings },
    /// A PHP project's settings changed (it restarts if it runs).
    ProjectSet { name: String, settings: ProjectSettings },
    ProjectStart { name: String },
    ProjectStop { name: String },
    /// A version of PHP, nginx, MySQL or MariaDB installed (in the background), as published.
    EnvInstall { kind: crate::envs::Kind, version: String },
    Rename { pane: u64, name: Option<String> },
    Close { pane: u64 },
    /// A view of Ronnie proposed to the user.
    Show { what: View },
    Profile(NewProfile),
    /// A saved profile opened (in the background).
    OpenProfile { name: String },
    /// The SSH servers saved (never their passwords).
    Hosts,
    /// The database connections saved (never their passwords).
    Dbs,
    /// Ronnie's settings (as config.json keeps them), or one of them (a dotted path).
    Settings { key: Option<String> },
    /// A setting changed: its dotted path, its value (JSON, or else a text).
    Set { key: String, value: String },
    /// The themes and wallpapers to pick from.
    Themes,
    /// A database connection opened and shown, at a database (or a table of it) if given.
    OpenDb { name: String, at: Option<String> },
    /// An SSH server saved (in the left column).
    Host(NewHost),
    /// The music player (`ronnie music …`, see `crate::musiccli`).
    Music { act: MusicAsk },
}

/// What the music player is asked.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "music", rename_all = "kebab-case")]
pub enum MusicAsk {
    /// What plays, what comes.
    Status,
    /// These songs, in order (shuffled first), named so in the player.
    Play { name: String, songs: Vec<crate::subsonic::Song>, shuffle: bool },
    Album { id: String, name: String },
    /// Songs drawn at random, of a genre (None: any).
    Radio { genre: Option<String> },
    Liked,
    /// Songs played after those coming.
    Queue { songs: Vec<crate::subsonic::Song> },
    Toggle,
    Pause,
    Resume,
    Next,
    Previous,
    Stop,
    /// The volume said (None), or set.
    Volume { percent: Option<u8> },
    Seek { seconds: u32 },
}

/// An SSH server to save. No password ever comes this way: for one saved by Ronnie, the user types
/// it in the server's settings.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct NewHost {
    pub name: String,
    pub host: String,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    /// A private key file.
    #[serde(default)]
    pub key: Option<PathBuf>,
    /// Jump host(s), as for `ssh -J`.
    #[serde(default)]
    pub jump: Option<String>,
    /// auto, key, password, ask, interactive.
    #[serde(default)]
    pub auth: Option<String>,
    /// A group of the SSH section (made if there is none of that name).
    #[serde(default)]
    pub group: Option<String>,
    /// The folder sessions start in on the server.
    #[serde(default)]
    pub dir: Option<String>,
    /// "#rrggbb".
    #[serde(default)]
    pub color: Option<String>,
}

/// What can be shown: a pane (its tab), the notes (one of them), the mails caught, the Dev page.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum View {
    Pane(u64),
    Notes,
    Note(String),
    Mails,
    Mail(String),
    Dev,
    /// A page of the dock: local, files, ssh, db, music, notes, dev, projects, track; or settings.
    Page(String),
}

/// A PHP project's settings, as given (each one left as it is when None).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ProjectSettings {
    /// php, wordpress, prestashop, laravel.
    #[serde(default)]
    pub kind: Option<String>,
    /// An installed PHP version (or its line: 8.3).
    #[serde(default)]
    pub php: Option<String>,
    /// The site's root in its folder ("public"…; "" the folder itself).
    #[serde(default)]
    pub root: Option<String>,
    /// none, mysql, mariadb (the newest installed), or mysql:8.4.3…
    #[serde(default)]
    pub db: Option<String>,
}

/// A profile to save: its panes side by side (or one under the other), each in its folder.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct NewProfile {
    pub name: String,
    /// "#rrggbb".
    #[serde(default)]
    pub color: Option<String>,
    pub panes: Vec<NewPane>,
    /// One under the other rather than side by side.
    #[serde(default)]
    pub down: bool,
    /// Opened right away (in the background).
    #[serde(default)]
    pub open: bool,
    /// The profile of that name changed rather than refused (its panes, its color if given).
    #[serde(default)]
    pub replace: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct NewPane {
    pub cwd: PathBuf,
    #[serde(default)]
    pub name: Option<String>,
    /// Typed as the pane starts, each time the profile opens (one command a line).
    #[serde(default)]
    pub startup: Option<String>,
    #[serde(default)]
    pub node: Option<String>,
}

/// An ask as left for Ronnie: its id (the answer's file), and the pane asking (its RONNIE_PANE).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Asked {
    pub id: String,
    pub pane: String,
    pub ask: Ask,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Answer {
    pub ok: bool,
    pub text: String,
}

/// Answers `asked` (in the events folder of this Ronnie).
pub fn answer(asked: &Asked, ok: bool, text: impl Into<String>) {
    let Some(dir) = crate::claude::events_dir() else { return };
    if !asked.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return;
    }
    if let Ok(json) = serde_json::to_string(&Answer { ok, text: text.into() }) {
        let _ = crate::claude::write_atomic(&dir.join("answers").join(format!("{}.json", asked.id)), &json);
    }
}

/// Leaves `ask` for the Ronnie of this pane and waits for its answer.
pub(crate) fn ask(ask: Ask) -> Result<String, String> {
    let (Some(dir), Ok(pane)) = (std::env::var_os("RONNIE_CLAUDE_EVENTS"), std::env::var("RONNIE_PANE")) else {
        return Err("not in a pane of Ronnie".into());
    };
    let dir = PathBuf::from(dir);
    let id = uuid::Uuid::new_v4().to_string();
    let json = serde_json::to_string(&Asked { id: id.clone(), pane, ask }).map_err(|e| e.to_string())?;
    crate::claude::write_atomic(&dir.join(format!("{id}.ask")), &json).map_err(|e| e.to_string())?;
    let reply = dir.join("answers").join(format!("{id}.json"));
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        if let Some(answer) = std::fs::read_to_string(&reply).ok().and_then(|t| serde_json::from_str::<Answer>(&t).ok()) {
            let _ = std::fs::remove_file(&reply);
            return if answer.ok { Ok(answer.text) } else { Err(answer.text) };
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = std::fs::remove_file(dir.join(format!("{id}.ask")));
    Err("Ronnie didn't answer (its window may be minimized or busy)".into())
}

pub const USAGE: &str = "\
Ronnie, driven from one of its panes (pane numbers: see `ronnie panes`):
  ronnie panes                          windows, tabs, panes (folder, program, Node.js), profiles
  ronnie run [--down] [--in PANE] [--name N] [--cwd DIR] <command…>
                                        split this pane (or PANE, in any tab), the new one running <command>
  ronnie tab [--name N] [--cwd DIR] [<command…>]
                                        a new tab, in the background
  ronnie output <pane> [--lines N]      the last lines a pane shows (60)
  ronnie type <pane> <text…>            type a line in a pane, then Return
  ronnie type <pane> --no-enter <text…> type text in a pane, without Return
  ronnie keys <pane> <key…>             press keys in a pane, in turn: ctrl-c (stop what runs), ctrl-d,
                                        ctrl-z, ctrl-<letter>, enter, esc, tab, backspace, space,
                                        up, down, left, right, home, end, pageup, pagedown, delete,
                                        or one character (q, y, n, :…). E.g. `ronnie keys 3 ctrl-c`,
                                        then `ronnie type 3 npm run dev` to restart a server
  ronnie cd <pane> <dir>                change a pane's folder
  ronnie node                           Node.js versions installed
  ronnie node <pane> <version|system>   a pane's Node.js version, from its next command
  ronnie node available                 the newest version of each line on nodejs.org (LTS marked)
  ronnie node install <latest|lts|22|vX.Y.Z>
                                        install a Node.js version (the newest matching)
  ronnie rename <pane> [name]           name a pane (no name: unnamed)
  ronnie close <pane>                   close a pane
  ronnie show <pane|notes|note ID|mails|mail ID|dev|local|files|ssh|db|music|projects|track|settings>
                                        show it to the user, at once
  ronnie open <file>                    propose a file in the editor beside the terminals
  ronnie profile < profile.json         save a profile: {\"name\", \"color\"?: \"#rrggbb\", \"down\"?, \"open\"?,
                                        \"replace\"?, \"panes\": [{\"cwd\", \"name\"?, \"startup\"?, \"node\"?}]}
                                        (refused when one has that name or a folder: \"replace\" changes it)
  ronnie profile open <name>            open a saved profile (in the background)
  ronnie settings [key]                 Ronnie's settings (JSON, as config.json keeps them), or one
  ronnie set <key> <value>              change a setting at once, as in Settings (key: a dotted path,
                                        e.g. theme, wallpaper, language, font_size, recap.hour;
                                        value: JSON, or else taken as text)
  ronnie themes                         the themes and wallpapers to pick from
  ronnie db                             the database connections saved (name, engine, address, SSH server)
  ronnie db open <name> [database[/table]]
                                        open a connection and show it, at a database or a table
                                        (<name>: the connection's, or its SSH server's when it has one)
  ronnie ssh                            the SSH servers saved (name, address, login, group)
  ronnie ssh add <name> <[user@]host[:port]> [--key FILE] [--jump J] [--group G] [--dir D]
                 [--auth auto|key|password|ask|interactive] [--color #rrggbb]
                                        save an SSH server (never a password: for `password`,
                                        the user types it in the server's settings in Ronnie)
  ronnie projects                       the PHP projects (\"My PHP projects\"): state, address, PHP, database
  ronnie project new <name> [--kind php|laravel|wordpress|prestashop] [--php V] [--root DIR]
                 [--db none|mysql|mariadb[:V]]
                                        a new PHP project, its folder made in the folder of the projects
  ronnie project set <name> [--kind K] [--php V] [--root DIR] [--db D]
                                        change a PHP project's settings (restarted if it runs)
  ronnie project start|stop <name>      start or stop a PHP project (its PHP, nginx, database)
  ronnie env [php|nginx|mysql|mariadb]  the versions installed in Ronnie
  ronnie env available <kind>           the versions published for this computer
  ronnie env install <kind> <version|latest|8.3|stable>
                                        install one, in the background (ask the user first)
  ronnie note [--folder F] [file]       add a Markdown note (else from stdin)
  ronnie note --edit <id> [file]        replace a note's Markdown (else from stdin)
  ronnie note --append <id> [file]      add Markdown at a note's end (else from stdin)
  ronnie notes [words…]                 the notes (matching all the words): id, folder, date, title
  ronnie notes show <id>                a note's Markdown
  ronnie mails [words…] [--limit N]     the mails caught (Dev > test mailbox), newest first
  ronnie mails show <id|last> [--html | --source]
                                        a mail: headers, text (or its HTML, or as it came)
Project tracking (\"Suivi\", kept on floor with the user's account; <project>: its name, \"client/name\" or id):
  ronnie track                          the projects: client, name, role, time spent, counter left
  ronnie track show <project> [--all]   its counters, quotes, members and tasks (the last 30; --all)
  ronnie track new <name> [--client C] [--color #rrggbb]
                                        a new project (a new client: its first project)
  ronnie track task <project> <duration> <description…> [--day D]
                 [--counter [label|id] | --quote <number|label|id> | --free | --maintenance] [--item I] [--by NAME]
                                        log time spent: duration 1h30, 1,5, 45m; day 18/11, hier; the
                                        description in Markdown; --item: on a planned task (its quote);
                                        --by: who asked for it;
                                        no charge given: the project's current counter
  ronnie track item <project> <title…> [--quote Q] [--parent I] [--hours H] [--body MD]
                 [--status todo|doing|done]
                                        a planned task of a quote (or of the project), a sub-task with
                                        --parent (3 levels at most), its estimate, its Markdown details
  ronnie track item status <project> <item> <todo|doing|done>
  ronnie track item rm <project> <item>
  ronnie track task rm <project> <task id>
                                        delete a task
  ronnie track counter <project> <hours> [label…] [--day D]
                                        a new hour counter (the client bought hours)
  ronnie track counter close <project> <label|id>
                                        close a counter (used up)
  ronnie track quote <project> <label…> [--number N] [--hours H] [--day D]
                                        a new quote";

/// The commands of this module: None when `ronnie` was started for something else.
pub fn run_cli() -> Option<Result<(), String>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (command, rest) = args.split_first()?;
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    let result = match command.as_str() {
        "panes" => ask(Ask::Panes),
        "run" => run(&rest),
        "tab" => tab(&rest),
        "output" => pane_arg(&rest).and_then(|(pane, rest)| {
            let lines = match rest {
                ["--lines", n] => n.parse().map_err(|_| "--lines: a number".to_owned())?,
                [] => 60,
                _ => return Err(USAGE.to_owned()),
            };
            ask(Ask::Output { pane, lines })
        }),
        "type" => pane_arg(&rest).and_then(|(pane, text)| match text {
            [] | ["--no-enter"] => Err(USAGE.into()),
            ["--no-enter", text @ ..] => ask(Ask::Keys { pane, text: text.join(" ") }),
            _ => ask(Ask::Type { pane, text: text.join(" ") }),
        }),
        "keys" => pane_arg(&rest).and_then(|(pane, names)| {
            if names.is_empty() {
                return Err(USAGE.into());
            }
            let text = names.iter().map(|n| key_bytes(n)).collect::<Result<String, String>>()?;
            ask(Ask::Keys { pane, text })
        }),
        "cd" => match pane_arg(&rest) {
            Ok((pane, [dir])) => absolute(dir).and_then(|dir| ask(Ask::Cd { pane, dir })),
            Ok(_) => Err(USAGE.into()),
            Err(e) => Err(e),
        },
        "node" => match rest.as_slice() {
            [] => Ok(installed_node()),
            ["install", spec] => resolve_node(spec).and_then(|version| ask(Ask::NodeInstall { version })),
            ["available"] => available_node(),
            _ => match pane_arg(&rest) {
                Ok((pane, [version])) => ask(Ask::Node { pane, version: (*version != "system").then(|| (*version).to_owned()) }),
                Ok(_) => Err(USAGE.into()),
                Err(e) => Err(e),
            },
        },
        "rename" => pane_arg(&rest).and_then(|(pane, name)| ask(Ask::Rename { pane, name: (!name.is_empty()).then(|| name.join(" ")) })),
        "close" => match pane_arg(&rest) {
            Ok((pane, [])) => ask(Ask::Close { pane }),
            Ok(_) => Err(USAGE.into()),
            Err(e) => Err(e),
        },
        "show" => view(&rest).and_then(|what| ask(Ask::Show { what })),
        "open" => match rest.as_slice() {
            [path] => absolute(path).and_then(|path| ask(Ask::Open { path })),
            _ => Err(USAGE.into()),
        },
        "profile" => match rest.as_slice() {
            ["open", name @ ..] if !name.is_empty() => ask(Ask::OpenProfile { name: name.join(" ") }),
            [] => profile(),
            _ => Err(USAGE.into()),
        },
        "projects" => ask(Ask::Projects),
        "project" => project(&rest),
        "env" => env(&rest),
        "notes" => notes(&rest),
        "mails" => mails(&rest),
        "track" => crate::track::cli(&rest),
        "music" => crate::musiccli::cli(&rest),
        "settings" => match rest.as_slice() {
            [] => ask(Ask::Settings { key: None }),
            [key] => ask(Ask::Settings { key: Some((*key).to_owned()) }),
            _ => Err(USAGE.into()),
        },
        "set" => match rest.as_slice() {
            [key, value @ ..] if !value.is_empty() => ask(Ask::Set { key: (*key).to_owned(), value: value.join(" ") }),
            _ => Err(USAGE.into()),
        },
        "themes" => ask(Ask::Themes),
        "db" => match rest.as_slice() {
            [] => ask(Ask::Dbs),
            ["open", name] => ask(Ask::OpenDb { name: (*name).to_owned(), at: None }),
            ["open", name, at] => ask(Ask::OpenDb { name: (*name).to_owned(), at: Some((*at).to_owned()) }),
            _ => Err(USAGE.into()),
        },
        "ssh" => match rest.as_slice() {
            [] => ask(Ask::Hosts),
            ["add", rest @ ..] => new_host(rest).and_then(|h| ask(Ask::Host(h))),
            _ => Err(USAGE.into()),
        },
        _ => return None,
    };
    Some(result.map(|text| {
        if !text.is_empty() {
            println!("{}", text.trim_end());
        }
    }))
}

/// What a key named so sends to a terminal (as xterm does, the arrows in normal cursor mode).
fn key_bytes(name: &str) -> Result<String, String> {
    let lower = name.to_ascii_lowercase();
    let ctrl = lower.strip_prefix("ctrl-").or_else(|| lower.strip_prefix("ctrl+")).or_else(|| lower.strip_prefix("c-"));
    if let Some(key) = ctrl {
        return match key.as_bytes() {
            [c @ b'a'..=b'z'] => Ok(((c & 0x1f) as char).to_string()),
            [b'['] => Ok("\x1b".into()),
            [b'\\'] => Ok("\x1c".into()),
            _ => Err(format!("{name}: ctrl-<letter>, e.g. ctrl-c")),
        };
    }
    Ok(match lower.as_str() {
        "enter" | "return" => "\r",
        "esc" | "escape" => "\x1b",
        "tab" => "\t",
        "backspace" => "\x7f",
        "space" => " ",
        "up" => "\x1b[A",
        "down" => "\x1b[B",
        "right" => "\x1b[C",
        "left" => "\x1b[D",
        "home" => "\x1b[H",
        "end" => "\x1b[F",
        "pageup" => "\x1b[5~",
        "pagedown" => "\x1b[6~",
        "delete" | "del" => "\x1b[3~",
        _ if name.chars().count() == 1 => name,
        _ => return Err(format!("{name}: an unknown key (see `ronnie help`); text goes with `ronnie type <pane> --no-enter`")),
    }
    .to_owned())
}

fn pane_arg<'a>(rest: &'a [&'a str]) -> Result<(u64, &'a [&'a str]), String> {
    let (pane, rest) = rest.split_first().ok_or(USAGE)?;
    let pane = pane.trim_start_matches('#').parse().map_err(|_| format!("{pane}: a pane's number (see `ronnie panes`)"))?;
    Ok((pane, rest))
}

/// A path as given, made absolute from this folder.
fn absolute(path: &str) -> Result<PathBuf, String> {
    let path = crate::ssh::expand_home(std::path::Path::new(path));
    if path.is_absolute() {
        return Ok(path);
    }
    Ok(std::env::current_dir().map_err(|e| e.to_string())?.join(path))
}

/// `--down`, `--name N`, `--cwd DIR` then the command's words.
/// `run`'s and `tab`'s options, then the command.
struct Options<'a> {
    down: bool,
    name: Option<String>,
    cwd: Option<PathBuf>,
    into: Option<u64>,
    command: &'a [&'a str],
}

fn options<'a>(rest: &'a [&'a str]) -> Result<Options<'a>, String> {
    let (mut down, mut name, mut cwd, mut into, mut k) = (false, None, None, None, 0);
    while k < rest.len() {
        match rest[k] {
            "--down" => down = true,
            "--in" => {
                k += 1;
                into = Some(pane_arg(&rest[k.min(rest.len())..]).map_err(|_| "--in: which pane? (see `ronnie panes`)")?.0);
            }
            "--name" => {
                k += 1;
                name = Some(rest.get(k).ok_or("--name: which name?")?.to_string());
            }
            "--cwd" => {
                k += 1;
                cwd = Some(absolute(rest.get(k).ok_or("--cwd: which folder?")?)?);
            }
            "--" => {
                k += 1;
                break;
            }
            _ => break,
        }
        k += 1;
    }
    Ok(Options { down, name, cwd, into, command: &rest[k..] })
}

fn run(rest: &[&str]) -> Result<String, String> {
    let Options { down, name, cwd, into, command } = options(rest)?;
    if command.is_empty() {
        return Err(USAGE.into());
    }
    ask(Ask::Run { command: command.join(" "), cwd, down, name, into })
}

fn tab(rest: &[&str]) -> Result<String, String> {
    let Options { name, cwd, command, .. } = options(rest)?;
    let cwd = match cwd {
        Some(cwd) => Some(cwd),
        None => std::env::current_dir().ok(),
    };
    ask(Ask::Tab { cwd, command: (!command.is_empty()).then(|| command.join(" ")), name })
}

/// `ronnie project new|set|start|stop <name> [options]`.
fn project(rest: &[&str]) -> Result<String, String> {
    let (action, rest) = rest.split_first().ok_or(USAGE)?;
    let mut settings = ProjectSettings::default();
    let mut name = Vec::new();
    let mut it = rest.iter();
    while let Some(word) = it.next() {
        let mut value = || it.next().map(|v| (*v).to_owned()).ok_or_else(|| format!("{word}: a value after it"));
        match *word {
            "--kind" => settings.kind = Some(value()?),
            "--php" => settings.php = Some(value()?),
            "--root" => settings.root = Some(value()?),
            "--db" => settings.db = Some(value()?),
            w if w.starts_with("--") => return Err(format!("{w}: unknown option\n{USAGE}")),
            w => name.push(w),
        }
    }
    if name.is_empty() {
        return Err(USAGE.into());
    }
    let name = name.join(" ");
    let plain = settings == ProjectSettings::default();
    match *action {
        "new" => ask(Ask::ProjectNew { name, settings }),
        "set" if !plain => ask(Ask::ProjectSet { name, settings }),
        "start" if plain => ask(Ask::ProjectStart { name }),
        "stop" if plain => ask(Ask::ProjectStop { name }),
        _ => Err(USAGE.into()),
    }
}

fn env_kind(word: &str) -> Result<crate::envs::Kind, String> {
    use crate::envs::Kind;
    Ok(match word.to_lowercase().as_str() {
        "php" => Kind::Php,
        "nginx" => Kind::Nginx,
        "mysql" => Kind::Mysql,
        "mariadb" => Kind::Mariadb,
        _ => return Err(format!("{word}: php, nginx, mysql or mariadb")),
    })
}

/// `ronnie env [kind]`, `env available <kind>`, `env install <kind> <version|latest|line>`.
fn env(rest: &[&str]) -> Result<String, String> {
    use crate::envs::{self, Kind};
    match rest {
        [] => Ok(Kind::ALL.iter().map(|k| installed_env(*k)).collect::<Vec<_>>().join("\n")),
        [kind] => env_kind(kind).map(installed_env),
        ["available", kind] => {
            let kind = env_kind(kind)?;
            let releases = envs::releases(kind).map_err(|e| format!("{e:#}"))?;
            let installed = envs::installed(kind);
            let lines: Vec<String> = releases.iter().take(16).map(|r| format!("{}  {}{}", r.version, r.note, if installed.contains(&r.version) { "  (installed)" } else { "" })).collect();
            Ok(format!("{} published for this computer ({}), the newest first:\n{}", kind.name(), kind.source(), lines.join("\n")))
        }
        ["install", kind, spec] => {
            let kind = env_kind(kind)?;
            let releases = envs::releases(kind).map_err(|e| format!("{e:#}"))?;
            let spec = spec.trim().trim_start_matches('v');
            let found = match spec.to_lowercase().as_str() {
                "latest" => releases.first(),
                s => releases.iter().find(|r| r.version == s).or_else(|| releases.iter().find(|r| r.note.eq_ignore_ascii_case(s) || r.version.starts_with(&format!("{s}.")))),
            };
            let version = found.map(|r| r.version.clone()).ok_or_else(|| format!("no {} {spec} published (`ronnie env available {}`)", kind.name(), kind.name().to_lowercase()))?;
            ask(Ask::EnvInstall { kind, version })
        }
        _ => Err(USAGE.into()),
    }
}

fn installed_env(kind: crate::envs::Kind) -> String {
    let installed = crate::envs::installed(kind);
    let system = crate::envs::system_only(kind).map(|how| format!(" (not published for this computer: the system's, installed with `{how}`)")).unwrap_or_default();
    if installed.is_empty() {
        format!("{}: none installed in Ronnie{system}", kind.name())
    } else if kind == crate::envs::Kind::Php {
        // Its command line program, for composer, artisan…: no PHP on the system needed.
        let each: Vec<String> = installed.iter().map(|v| crate::envs::php_cli(v).map_or_else(|| v.clone(), |cli| format!("{v} ({})", cli.display()))).collect();
        format!("PHP: {}{system}", each.join(", "))
    } else {
        format!("{}: {}{system}", kind.name(), installed.join(", "))
    }
}

fn view(rest: &[&str]) -> Result<View, String> {
    Ok(match rest {
        ["notes"] => View::Notes,
        ["note", id] => View::Note((*id).to_owned()),
        ["mails"] => View::Mails,
        ["mail", id] => View::Mail(mail_id(id)?),
        ["dev"] => View::Dev,
        [page @ ("local" | "files" | "ssh" | "db" | "music" | "projects" | "track" | "settings")] => View::Page((*page).to_owned()),
        [_] => View::Pane(pane_arg(rest)?.0),
        _ => return Err(USAGE.into()),
    })
}

/// `ronnie ssh add`'s words: its name, its address, its options.
fn new_host(words: &[&str]) -> Result<NewHost, String> {
    let mut host = NewHost::default();
    let mut plain = Vec::new();
    let mut it = words.iter();
    while let Some(word) = it.next() {
        let mut value = || it.next().map(|v| (*v).to_owned()).ok_or_else(|| format!("{word}: a value after it"));
        match *word {
            "--key" => host.key = Some(absolute(&value()?)?),
            "--jump" => host.jump = Some(value()?),
            "--group" => host.group = Some(value()?),
            "--dir" => host.dir = Some(value()?),
            "--auth" => host.auth = Some(value()?),
            "--color" => host.color = Some(value()?),
            "--password" | "-p" => return Err("no password on the command line: save the server, then the user types it in its settings in Ronnie".into()),
            w if w.starts_with("--") => return Err(format!("{w}: unknown option\n{USAGE}")),
            w => plain.push(w),
        }
    }
    let [name, address] = plain.as_slice() else { return Err(USAGE.into()) };
    host.name = (*name).to_owned();
    let (user, rest) = match address.rsplit_once('@') {
        Some((u, r)) => (Some(u.to_owned()), r),
        None => (None, *address),
    };
    // host:port, but an IPv6 address ([::1]:2222, or bare) keeps its colons.
    let (addr, port) = match rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
        Some((v6, tail)) => (v6.to_owned(), tail.strip_prefix(':')),
        None => match rest.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => (h.to_owned(), Some(p)),
            _ => (rest.to_owned(), None),
        },
    };
    host.host = addr;
    host.user = user.filter(|u| !u.is_empty());
    host.port = match port {
        Some(p) => Some(p.parse().map_err(|_| format!("{p}: a port is a number"))?),
        None => None,
    };
    if host.host.is_empty() {
        return Err(USAGE.into());
    }
    Ok(host)
}

fn profile() -> Result<String, String> {
    let mut text = String::new();
    std::io::stdin().take(1 << 20).read_to_string(&mut text).map_err(|e| e.to_string())?;
    let mut profile: NewProfile = serde_json::from_str(&text).map_err(|e| format!("the profile's JSON: {e}"))?;
    if profile.name.trim().is_empty() || profile.panes.is_empty() {
        return Err("a profile needs a name and a pane at least".into());
    }
    for pane in &mut profile.panes {
        pane.cwd = absolute(&pane.cwd.to_string_lossy())?;
    }
    ask(Ask::Profile(profile))
}

fn installed_node() -> String {
    let installed = crate::node::installed();
    if installed.is_empty() {
        "No Node.js version installed in Ronnie (`ronnie node install vX.Y.Z`).".into()
    } else {
        format!("Node.js versions installed in Ronnie: {}", installed.join(", "))
    }
}

/// An exact version for `spec`: as given (vX.Y.Z), else the newest on nodejs.org that is "latest",
/// "lts", or of that line ("22", "v22", "22.11").
fn resolve_node(spec: &str) -> Result<String, String> {
    let spec = spec.trim();
    let v = if spec.starts_with('v') { spec.to_owned() } else { format!("v{spec}") };
    if v.split('.').count() == 3 {
        return Ok(v);
    }
    let releases = crate::node::releases().map_err(|e| format!("{e:#}"))?;
    let found = match spec.to_lowercase().as_str() {
        "latest" | "current" => releases.first(),
        "lts" => releases.iter().find(|r| r.lts.is_some()),
        _ => releases.iter().find(|r| r.version.starts_with(&format!("{v}."))),
    };
    found.map(|r| r.version.clone()).ok_or_else(|| format!("no Node.js {spec} on nodejs.org"))
}

/// The newest version of each of the last lines, from nodejs.org.
fn available_node() -> Result<String, String> {
    let releases = crate::node::releases().map_err(|e| format!("{e:#}"))?;
    let installed = crate::node::installed();
    let mut lines = Vec::new();
    let mut majors = Vec::new();
    for r in &releases {
        let major = crate::node::parse(&r.version).0;
        if majors.contains(&major) {
            continue;
        }
        majors.push(major);
        let mut line = format!("{}  {}", r.version, r.date);
        if let Some(lts) = &r.lts {
            line.push_str(&format!("  LTS {lts}"));
        }
        if installed.contains(&r.version) {
            line.push_str("  (installed)");
        }
        lines.push(line);
        if lines.len() == 8 {
            break;
        }
    }
    Ok(format!("{}
Installed in Ronnie: {}", lines.join("\n"), if installed.is_empty() { "none".into() } else { installed.join(", ") }))
}

/// The notes as saved (a change made in the last seconds may not be yet).
#[derive(Deserialize, Default)]
#[serde(default)]
struct NotesFile {
    folders: Vec<NoteFolder>,
    notes: Vec<NoteEntry>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NoteFolder {
    id: String,
    name: String,
    parent: Option<String>,
    deleted: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NoteEntry {
    id: String,
    folder: Option<String>,
    text: String,
    updated: i64,
    trashed: Option<i64>,
}

/// The full id of the note (not in the bin) whose id starts with `prefix`.
pub fn note_id(prefix: &str) -> Result<String, String> {
    let path = crate::config::config_dir().ok_or("no config folder")?.join("notes.json");
    let file: NotesFile = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        Err(_) => NotesFile::default(),
    };
    let found: Vec<&NoteEntry> = file.notes.iter().filter(|n| n.trashed.is_none() && !prefix.is_empty() && n.id.starts_with(prefix)).collect();
    match found.as_slice() {
        [note] => Ok(note.id.clone()),
        [] => Err(format!("no note {prefix}")),
        _ => Err(format!("{prefix}: several notes, give more of the id")),
    }
}

fn notes(rest: &[&str]) -> Result<String, String> {
    let path = crate::config::config_dir().ok_or("no config folder")?.join("notes.json");
    let file: NotesFile = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        Err(_) => NotesFile::default(),
    };
    let live: Vec<&NoteEntry> = file.notes.iter().filter(|n| n.trashed.is_none()).collect();
    if let ["show", id] = rest {
        let found: Vec<&&NoteEntry> = live.iter().filter(|n| n.id.starts_with(id)).collect();
        return match found.as_slice() {
            [note] => Ok(note.text.clone()),
            [] => Err(format!("no note {id}")),
            _ => Err(format!("{id}: several notes, give more of the id")),
        };
    }
    let folder_path = |id: &Option<String>| -> String {
        let mut names = Vec::new();
        let mut at = id.clone();
        while let Some(f) = at.as_ref().and_then(|id| file.folders.iter().find(|f| &f.id == id && !f.deleted)) {
            names.insert(0, f.name.clone());
            at = f.parent.clone();
            if names.len() > 20 {
                break;
            }
        }
        if names.is_empty() { "Notes".into() } else { names.join(" / ") }
    };
    let words: Vec<String> = rest.iter().map(|w| w.to_lowercase()).collect();
    let mut found: Vec<&&NoteEntry> = live.iter().filter(|n| {
        let hay = format!("{}\n{}", folder_path(&n.folder), n.text).to_lowercase();
        words.iter().all(|w| hay.contains(w.as_str()))
    }).collect();
    found.sort_by_key(|n| std::cmp::Reverse(n.updated));
    if found.is_empty() {
        return Ok("No note.".into());
    }
    let lines: Vec<String> = found.iter().map(|n| {
        let title = n.text.lines().map(|l| l.trim().trim_start_matches('#').trim()).find(|l| !l.is_empty()).unwrap_or("");
        format!("{}  {}  [{}]  {}", &n.id[..8.min(n.id.len())], date(n.updated / 1000), folder_path(&n.folder), title)
    }).collect();
    Ok(format!("{}\n(`ronnie notes show <id>` for one)", lines.join("\n")))
}

fn date(secs: i64) -> String {
    use chrono::TimeZone as _;
    chrono::Local.timestamp_opt(secs, 0).single().map_or_else(String::new, |d| d.format("%Y-%m-%d %H:%M").to_string())
}

fn mail_id(id: &str) -> Result<String, String> {
    if id != "last" {
        return Ok(id.to_owned());
    }
    let store = crate::mailbox::Store::load();
    let store = store.lock().unwrap();
    store.mails.first().map(|m| m.id.clone()).ok_or_else(|| "no mail caught".to_owned())
}

fn mails(rest: &[&str]) -> Result<String, String> {
    if let ["show", id, how @ ..] = rest {
        let id = mail_id(id)?;
        let raw = crate::mailbox::raw(&id).ok_or_else(|| format!("no mail {id}"))?;
        if how == ["--source"] {
            return Ok(String::from_utf8_lossy(&raw).into_owned());
        }
        let message = mail_parser::MessageParser::default().parse(&raw).ok_or("unreadable mail")?;
        let addresses = |a: Option<&mail_parser::Address>| crate::mailbox::format_address(a).join(", ");
        if how == ["--html"] {
            return message.body_html(0).map(|h| h.into_owned()).ok_or_else(|| "no HTML in this mail".into());
        }
        if !how.is_empty() {
            return Err(USAGE.into());
        }
        let mut out = format!(
            "From: {}\nTo: {}\nCc: {}\nSubject: {}\nDate: {}\n",
            addresses(message.from()),
            addresses(message.to()),
            addresses(message.cc()),
            message.subject().unwrap_or_default(),
            message.date().map(|d| d.to_rfc3339()).unwrap_or_default(),
        );
        let attachments: Vec<String> = message.attachments().map(|a| {
            use mail_parser::MimeHeaders as _;
            format!("{} ({} bytes)", a.attachment_name().unwrap_or("?"), a.contents().len())
        }).collect();
        if !attachments.is_empty() {
            out.push_str(&format!("Attachments: {}\n", attachments.join(", ")));
        }
        out.push_str(&format!("HTML: {}\n\n", if message.body_html(0).is_some() { "yes (`--html`)" } else { "no" }));
        out.push_str(&message.body_text(0).unwrap_or_default());
        return Ok(out);
    }
    let (mut words, mut limit, mut k) = (Vec::new(), 20, 0);
    while k < rest.len() {
        if rest[k] == "--limit" {
            k += 1;
            limit = rest.get(k).and_then(|n| n.parse().ok()).ok_or("--limit: a number")?;
        } else {
            words.push(rest[k].to_lowercase());
        }
        k += 1;
    }
    let store = crate::mailbox::Store::load();
    let store = store.lock().unwrap();
    let found: Vec<String> = store.mails.iter().filter(|m| m.matches(&words)).take(limit).map(|m| {
        let clip = if m.attachments > 0 { format!("  📎{}", m.attachments) } else { String::new() };
        format!("{}  {}  {}  →  {}  {}{clip}", m.id, date(m.received), m.from, m.to.join(", "), m.subject)
    }).collect();
    if found.is_empty() {
        return Ok("No mail caught.".into());
    }
    Ok(format!("{}\n(`ronnie mails show <id>` for one)", found.join("\n")))
}

/// Text without its colors (the terminal's dump).
pub fn plain(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            } else {
                chars.next();
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(key_bytes("ctrl-c").unwrap(), "\x03");
        assert_eq!(key_bytes("Ctrl+D").unwrap(), "\x04");
        assert_eq!(key_bytes("esc").unwrap(), "\x1b");
        assert_eq!(key_bytes("up").unwrap(), "\x1b[A");
        assert_eq!(key_bytes("q").unwrap(), "q");
        assert!(key_bytes("ctrl-1").is_err());
        assert!(key_bytes("hello").is_err());
    }

    #[test]
    fn asks_round_trip() {
        let ask = Ask::Run { command: "npm run dev".into(), cwd: None, down: true, name: Some("dev".into()), into: None };
        let json = serde_json::to_string(&ask).unwrap();
        assert!(json.contains("\"do\":\"run\""));
        assert_eq!(serde_json::from_str::<Ask>(&json).unwrap(), ask);
        let show = serde_json::to_string(&Ask::Show { what: View::Pane(3) }).unwrap();
        assert_eq!(serde_json::from_str::<Ask>(&show).unwrap(), Ask::Show { what: View::Pane(3) });
    }

    #[test]
    fn run_splits_another_pane() {
        let o = options(&["--in", "#4", "--down", "--name", "front", "npm", "run", "dev"]).unwrap();
        assert_eq!((o.into, o.down, o.name.as_deref(), o.command), (Some(4), true, Some("front"), &["npm", "run", "dev"][..]));
        assert!(options(&["--in"]).is_err());
        assert!(options(&["--in", "front", "npm"]).is_err());
        // An ask from an older Ronnie (no `into`) still reads.
        let old = r#"{"do":"run","command":"ls","cwd":null,"down":false,"name":null}"#;
        assert!(matches!(serde_json::from_str::<Ask>(old).unwrap(), Ask::Run { into: None, .. }));
    }

    #[test]
    fn ssh_add_words() {
        let h = new_host(&["prod", "deploy@10.0.0.5:2222", "--group", "Clients", "--auth", "key", "--key", "/tmp/id"]).unwrap();
        assert_eq!((h.name.as_str(), h.host.as_str(), h.user.as_deref(), h.port, h.group.as_deref(), h.auth.as_deref()), ("prod", "10.0.0.5", Some("deploy"), Some(2222), Some("Clients"), Some("key")));
        let h = new_host(&["v6", "[::1]:2200"]).unwrap();
        assert_eq!((h.host.as_str(), h.port, h.user), ("::1", Some(2200), None));
        assert_eq!(new_host(&["v6", "fe80::1"]).unwrap().host, "fe80::1");
        assert!(new_host(&["x", "h", "--password", "secret"]).is_err());
        assert!(new_host(&["x"]).is_err());
    }

    #[test]
    fn strips_colors() {
        assert_eq!(plain(b"\x1b[0;1;32mok\x1b[0m done\r\n"), "ok done\n");
    }
}
