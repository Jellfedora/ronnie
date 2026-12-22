#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod askpass;
mod assist;
mod assistant;
mod awake;
mod cast;
mod backup;
mod codetext;
mod forgecli;
mod complete;
mod gitcore;
mod guard;
mod hostedit;
mod changelog;
mod claude;
mod config;
mod db;
mod dbview;
mod dragout;
mod drive;
mod eol;
mod floor;
mod health;
mod i18n;
mod log;
mod mailbox;
mod mailhtml;
mod mailread;
mod media_keys;
mod node;
mod notes;
mod envs;
mod eta;
mod files;
mod projects;
mod notify;
mod outlook;
#[cfg(target_os = "macos")]
mod knock;
mod openwith;
mod mssql;
mod musiccli;
mod subsonic;
mod sysmon;
mod pane;
mod putty;
mod diskscan;
mod procs;
mod recap;
mod screens;
mod sftp;
mod sshclaude;
mod shell;
mod ssh;
mod terminal;
mod theme;
mod track;
mod trackchat;
mod update;
mod ui;
mod voice;
mod waker;
mod worklog;
#[cfg(windows)]
mod start_menu;
#[cfg(windows)]
mod winproc;

fn main() {
    // Started by Chrome or Edge for Ronnie's Outlook extension: one request answered, no window.
    if outlook::is_host_call() {
        outlook::run_host();
        return;
    }
    // Started by launchd, as root: the knocks on the MacBook (the accelerometer read), no window.
    #[cfg(target_os = "macos")]
    if knock::is_sensor_call() {
        knock::run_sensor();
        return;
    }
    // Started by ssh to type a saved password: answer and exit before any window opens.
    ssh::run_askpass();
    if std::env::args().skip(1).any(|a| a == "--version" || a == "-V") {
        println!("ronnie {}{}", update::VERSION, if config::OFFICIAL { "" } else { " (dev)" });
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("help") || std::env::args().skip(1).any(|a| a == "--help" || a == "-h") {
        println!("Ronnie {} — Terminal Power Métal\n\nUsage: ronnie [--version | help]\n\nEnvironment:\n  RONNIE_CONFIG_DIR   use another config directory\n  RONNIE_UPDATE_CHECK look for updates even in a dev build\n\n{}", update::VERSION, format!("{}\n{}", drive::USAGE, musiccli::USAGE));
        return;
    }
    log::install_panic_hook();
    // ring and aws-lc-rs are both compiled in: without a default, rustls panics at its first connection.
    let _ = rustls::crypto::ring::default_provider().install_default();
    // Claude Code's status line command: keeps the plan's usage for the panes where Claude runs.
    if std::env::args().nth(1).as_deref() == Some("claude-statusline") {
        claude::run_statusline();
        return;
    }
    // Claude Code's hooks: Claude is done, or waits for the user.
    if std::env::args().nth(1).as_deref() == Some("claude-hook") {
        claude::run_hook();
        return;
    }
    // Ronnie driven from a pane by Claude: `ronnie panes`, `ronnie run`, `ronnie mails`…
    if let Some(result) = drive::run_cli() {
        if let Err(e) = result {
            eprintln!("ronnie: {e}");
            std::process::exit(1);
        }
        return;
    }
    // The Claude button over Teams (started by Ronnie).
    if std::env::args().nth(1).as_deref() == Some("teams-claude") {
        assist::run();
        return;
    }
    // A note for the Ronnie running (Claude adds them so).
    if std::env::args().nth(1).as_deref() == Some("note") {
        if let Err(e) = claude::run_note() {
            eprintln!("ronnie note: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(target_os = "linux")]
    update::integrate_appimage();
    log::info(&format!("start {}{}", update::VERSION, if config::OFFICIAL { "" } else { " dev" }));
    let (session, session_error) = config::load_session();
    let config = config::load_config();
    let theme = theme::Preset::find(config.as_ref().map_or(theme::DEFAULT_THEME, |c| &c.settings.theme)).theme();
    #[cfg(windows)]
    start_menu::ensure();

    ui::run(session, session_error, config, theme);
    // The windows are closed and their terminals dropped: what ran in them ends before Ronnie does.
    terminal::finish_ending();
}
