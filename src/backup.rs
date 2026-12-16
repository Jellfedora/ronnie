//! Exporting the configuration to a zip, and importing one, on this computer or another one (even
//! under another system): settings, SSH hosts, database connections, profiles, open tabs, SQL and shell
//! histories, terminal contents, the notes, the project tracking (its files and its conversations with
//! Claude), the week's recap, the browser's new tab (its settings), the conversations brought back from the SSH servers. Passwords and SSH key files go in too if asked, sealed with a password
//! chosen for the export.
//!
//! The automatic backup writes the same export, every day or week and when Ronnie closes, in a folder
//! of the user's choosing (a synced one: Nextcloud, Dropbox...), keeping the last few; its secrets are sealed
//! with a backup password saved apart, as the other passwords.
//!
//! An import replaces everything: the current configuration is moved aside (as by a reset), the zip's
//! is written, and Ronnie restarts. From another system, what only makes sense on the computer it came
//! from is left out: the tabs' and profiles' folders, the file manager's local folder, the shortcuts.

use serde::{Deserialize, Serialize};

use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::config::{self, Config, Layout, Session};
use crate::i18n::Strings;
use crate::update;

/// Bumped when a newer Ronnie writes zips an older one can't read.
pub const FORMAT: u32 = 1;
const MANIFEST: &str = "manifest.json";
const SECRETS: &str = "secrets.bin";
const MAGIC: &[u8] = b"RONNIE-SECRETS-1";
/// Files and folders of the config folder that travel (the rest belongs to this computer).
const FILES: &[&str] = &["config.json", "session.json", "db-history.json", "notes.json", "claude-worklog.json", "recap.json", "track.json", "newtab.json"];
/// Folders taken whole, their sub-folders too (`FOLDER_DEPTH` levels at most): the histories, the
/// terminals' contents, the notes' images, the project tracking's files and its conversations with
/// Claude, the conversations brought back from the SSH servers.
const FOLDERS: &[&str] = &["history", "scrollback", "notes-files", "track-files", "track-chats", "ssh-claude"];
const FOLDER_DEPTH: usize = 4;
/// Where the SSH keys of an import go, in the config folder.
const KEYS: &str = "keys";
pub const MIN_PASSWORD: usize = 8;
/// The automatic backups' names: the prefix, then the day ("2026-10-22") and ".zip". A dev build's
/// are apart, should it back up to the same folder.
const AUTO_PREFIX: &str = if config::OFFICIAL { "ronnie-backup-" } else { "ronnie-dev-backup-" };
/// The backup password's id among the saved passwords.
pub const AUTO_PASSWORD_ID: Uuid = Uuid::from_u128(0x7261_6e64_6f6d_2d62_6163_6b75_7000_0001);
/// How often Ronnie checks whether a backup is due.
pub const AUTO_EVERY: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// What an export holds, read before importing it.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Manifest {
    pub format: u32,
    pub version: String,
    /// "macos", "windows" or "linux".
    pub os: String,
    pub created: i64,
    pub secrets: bool,
    pub hosts: usize,
    pub databases: usize,
    pub profiles: usize,
    pub tabs: usize,
    /// Written by the automatic backup.
    #[serde(default)]
    pub auto: bool,
}

impl Manifest {
    pub fn other_os(&self) -> bool {
        self.os != os_id()
    }
}

/// Passwords by host or connection, and SSH key files by host (name, content).
#[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
pub struct Secrets {
    pub passwords: Vec<(Uuid, String)>,
    pub keys: Vec<(Uuid, String, Vec<u8>)>,
}

/// The automatic backup at work.
#[derive(Default)]
pub struct AutoBackupState {
    /// The last one written (or found in the folder): when, where.
    pub last: Option<(chrono::DateTime<chrono::Local>, PathBuf)>,
    /// Why the last one failed.
    pub error: Option<String>,
    /// One being written.
    pub job: Option<std::thread::JoinHandle<Result<PathBuf, String>>>,
    /// Last time today's was looked for (None: at the next frame).
    pub checked: Option<std::time::Instant>,
    /// The folder `last` was looked for in.
    pub seen: Option<PathBuf>,
}

impl AutoBackupState {
    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    /// Looks for today's backup at the next frame (the folder changed).
    pub fn check_now(&mut self) {
        self.checked = None;
    }
}

pub fn every_label(t: &Strings, every: config::BackupEvery) -> &'static str {
    match every {
        config::BackupEvery::Day => t.auto_backup_daily,
        config::BackupEvery::Week => t.auto_backup_weekly,
    }
}

pub fn auto_name(day: chrono::NaiveDate) -> String {
    format!("{AUTO_PREFIX}{}.zip", day.format("%Y-%m-%d"))
}

/// The automatic backups in `folder`, the newest first.
pub fn auto_backups(folder: &Path) -> Vec<(chrono::NaiveDate, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut found: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let day = chrono::NaiveDate::parse_from_str(name.strip_prefix(AUTO_PREFIX)?.strip_suffix(".zip")?, "%Y-%m-%d").ok()?;
            Some((day, e.path()))
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found
}

/// Whether a backup is due in `folder`: none written in the last `every` days.
pub fn auto_due(folder: &Path, every: config::BackupEvery) -> bool {
    let today = chrono::Local::now().date_naive();
    auto_backups(folder).first().is_none_or(|(day, _)| (today - *day).num_days() >= every.days())
}

/// Writes today's backup of config folder `dir` into `folder` (replacing the one written earlier
/// today), then deletes those past the `keep` newest.
pub fn write_auto(dir: &Path, folder: &Path, manifest: &Manifest, secrets: Option<(&Secrets, &str)>, keep: u32) -> Result<PathBuf, String> {
    // Not made when missing: a synced folder not there (a drive unplugged) is a problem to tell.
    if !folder.is_dir() {
        return Err(format!("{} : {}", folder.display(), std::io::Error::from(std::io::ErrorKind::NotFound)));
    }
    let name = auto_name(chrono::Local::now().date_naive());
    let out = folder.join(&name);
    // Written aside, then renamed: the sync never sends a half-written file.
    let tmp = folder.join(format!(".{name}.tmp"));
    write_export(dir, &tmp, manifest, secrets)?;
    std::fs::rename(&tmp, &out).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{} : {e}", out.display())
    })?;
    for (_, old) in auto_backups(folder).into_iter().skip(keep.max(1) as usize) {
        let _ = std::fs::remove_file(old);
    }
    Ok(out)
}

pub fn os_id() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

pub fn os_name(id: &str) -> &str {
    match id {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    }
}

/// Writes the export of config folder `dir` to `out`.
pub fn write_export(dir: &Path, out: &Path, manifest: &Manifest, secrets: Option<(&Secrets, &str)>) -> Result<(), String> {
    use std::io::Write as _;
    use zip::write::SimpleFileOptions;
    let written: Result<(), Box<dyn std::error::Error>> = (|| {
        let file = std::fs::File::create(out)?;
        let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
        let now = std::time::SystemTime::now();
        let options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(0o600)
            .last_modified_time(zip_time(now));
        // Each file keeps its own date, as in the config folder.
        let dated = |path: &Path| {
            let modified = std::fs::metadata(path).and_then(|m| m.modified()).unwrap_or(now);
            options.last_modified_time(zip_time(modified))
        };
        zip.start_file(MANIFEST, options)?;
        zip.write_all(&serde_json::to_vec_pretty(manifest)?)?;
        for name in FILES {
            if let Ok(bytes) = std::fs::read(dir.join(name)) {
                zip.start_file(*name, dated(&dir.join(name)))?;
                zip.write_all(&bytes)?;
            }
        }
        for folder in FOLDERS {
            for (name, path) in folder_files(&dir.join(folder), folder) {
                zip.start_file(name, dated(&path))?;
                zip.write_all(&std::fs::read(&path)?)?;
            }
        }
        if let Some((secrets, password)) = secrets {
            zip.start_file(SECRETS, options)?;
            zip.write_all(&seal(&serde_json::to_vec(secrets)?, password)?)?;
        }
        zip.finish()?.flush()?;
        Ok(())
    })();
    written.map_err(|e| {
        let _ = std::fs::remove_file(out);
        format!("{} : {e}", out.display())
    })
}

/// A file name that stays in its folder.
pub fn safe_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':'])
}

/// The files under `dir`, its sub-folders too (`FOLDER_DEPTH` levels at most, links never followed),
/// each named `<prefix>/<path>` as in the archive.
pub fn folder_files(dir: &Path, prefix: &str) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut todo = vec![(dir.to_path_buf(), prefix.to_owned(), 0)];
    while let Some((at, name, depth)) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else { continue };
        for entry in entries.flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else { continue };
            if !safe_name(&file) {
                continue;
            }
            if kind.is_file() {
                out.push((format!("{name}/{file}"), entry.path()));
            } else if kind.is_dir() && depth + 1 < FOLDER_DEPTH {
                todo.push((entry.path(), format!("{name}/{file}"), depth + 1));
            }
        }
    }
    out.sort();
    out
}

/// An archive's entry of one of `FOLDERS`: each part of its path a plain name, not too deep.
pub fn folder_entry(name: &str) -> bool {
    let parts: Vec<&str> = name.split('/').collect();
    parts.len() >= 2 && parts.len() <= FOLDER_DEPTH + 1 && FOLDERS.contains(&parts[0]) && parts[1..].iter().all(|p| safe_name(p))
}

/// `data` sealed with a key derived from `password` (Argon2id): magic, salt, nonce, ciphertext.
pub fn seal(data: &[u8], password: &str) -> Result<Vec<u8>, String> {
    use chacha20poly1305::aead::rand_core::RngCore;
    use chacha20poly1305::aead::{Aead, AeadCore, OsRng};
    use chacha20poly1305::{ChaCha20Poly1305, KeyInit};
    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);
    let key = derive(password, &salt)?;
    let nonce = ChaCha20Poly1305::generate_nonce(&mut OsRng);
    let sealed = ChaCha20Poly1305::new(&key).encrypt(&nonce, data).map_err(|_| "encryption failed".to_owned())?;
    Ok([MAGIC, &salt, &nonce, &sealed].concat())
}

/// The data sealed by `seal`; None if the password is wrong (or the data damaged).
pub fn open(bytes: &[u8], password: &str) -> Option<Vec<u8>> {
    use chacha20poly1305::aead::Aead;
    use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce};
    let rest = bytes.strip_prefix(MAGIC)?;
    let (salt, rest) = rest.split_at_checked(16)?;
    let (nonce, sealed) = rest.split_at_checked(12)?;
    let key = derive(password, salt).ok()?;
    ChaCha20Poly1305::new(&key).decrypt(Nonce::from_slice(nonce), sealed).ok()
}

pub fn derive(password: &str, salt: &[u8]) -> Result<chacha20poly1305::Key, String> {
    let mut key = chacha20poly1305::Key::default();
    argon2::Argon2::default().hash_password_into(password.as_bytes(), salt, &mut key).map_err(|e| e.to_string())?;
    Ok(key)
}

/// The manifest of the export at `path`.
pub fn read_manifest(path: &Path, t: &Strings) -> Result<Manifest, String> {
    let mut zip = open_zip(path)?;
    let manifest: Manifest = zip.by_name(MANIFEST).ok().and_then(|f| serde_json::from_reader(f).ok()).ok_or_else(|| t.backup_bad_file.to_owned())?;
    if manifest.format > FORMAT {
        return Err(t.backup_newer.to_owned());
    }
    Ok(manifest)
}

pub fn open_zip(path: &Path) -> Result<zip::ZipArchive<std::fs::File>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{} : {e}", path.display()))?;
    zip::ZipArchive::new(file).map_err(|e| format!("{} : {e}", path.display()))
}

/// An export read and checked, ready to be written (nothing on disk changed yet).
pub struct Prepared {
    pub config: Config,
    pub session: Option<Session>,
    /// Other files: path in the config folder, content.
    pub files: Vec<(String, Vec<u8>)>,
    pub secrets: Option<Secrets>,
}

/// Reads the export at `path`; `password` opens its secrets. From another system (`other_os`), the
/// folders and shortcuts are left out.
pub fn prepare(path: &Path, manifest: &Manifest, password: &str, t: &Strings) -> Result<Prepared, String> {
    use std::io::Read as _;
    let mut zip = open_zip(path)?;
    let mut read = |name: &str| -> Option<Vec<u8>> {
        let mut file = zip.by_name(name).ok()?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).ok()?;
        Some(bytes)
    };
    let text = read("config.json").ok_or_else(|| t.backup_bad_file.to_owned())?;
    let mut config = Config::from_json(&String::from_utf8_lossy(&text)).map_err(|e| format!("config.json : {e}"))?;
    let mut session = match read("session.json") {
        Some(bytes) => Some(serde_json::from_slice::<Session>(&bytes).map_err(|e| format!("session.json : {e}"))?),
        None => None,
    };
    let secrets = match (manifest.secrets, read(SECRETS)) {
        (true, Some(bytes)) => Some(open(&bytes, password).and_then(|b| serde_json::from_slice::<Secrets>(&b).ok()).ok_or_else(|| t.backup_wrong_password.to_owned())?),
        _ => None,
    };
    let mut files = Vec::new();
    for name in FILES.iter().filter(|n| !["config.json", "session.json"].contains(n)) {
        if let Some(bytes) = read(name) {
            files.push((name.to_string(), bytes));
        }
    }
    let names: Vec<String> = zip.file_names().map(str::to_owned).collect();
    for name in names {
        if folder_entry(&name) {
            let mut entry = zip.by_name(&name).map_err(|e| e.to_string())?;
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            files.push((name, bytes));
        }
    }

    if manifest.other_os() {
        config.settings.shortcuts = Default::default();
        for profile in &mut config.profiles {
            forget_folders(&mut profile.tab.layout);
        }
        for host in &mut config.ssh {
            host.sftp_local = None;
        }
        config.settings.auto_backup.folder = None;
        if let Some(session) = &mut session {
            let windows = session.windows.iter_mut().flat_map(|w| w.tabs.iter_mut());
            for tab in session.tabs.iter_mut().chain(session.closed.iter_mut()).chain(windows) {
                forget_folders(&mut tab.tab.layout);
            }
            for pane in &mut session.closed_panes {
                forget_folders(pane);
            }
        }
    }
    // Without them, nothing is said to be saved.
    if secrets.is_none() {
        for host in &mut config.ssh {
            host.password_saved = false;
        }
        for db in &mut config.databases {
            db.password_saved = false;
        }
        config.settings.subsonic.password_saved = false;
    }
    // The backup password isn't in the backup: it is the one just typed if this is an automatic backup
    // (a manual export may have another one).
    let mut secrets = secrets;
    match &mut secrets {
        Some(s) if manifest.auto && config.settings.auto_backup.password_saved => s.passwords.push((AUTO_PASSWORD_ID, password.to_owned())),
        _ => config.settings.auto_backup.password_saved = false,
    }
    Ok(Prepared { config, session, files, secrets })
}

pub fn forget_folders(layout: &mut Layout) {
    match layout {
        Layout::Pane { cwd, .. } => *cwd = None,
        Layout::Split { a, b, .. } => {
            forget_folders(a);
            forget_folders(b);
        }
    }
}

/// Writes an import into config folder `dir` (emptied before): its SSH keys in `dir/keys`, the hosts
/// pointing there when their key isn't found where it was. The passwords to save, returned.
pub fn write_import(dir: &Path, mut prepared: Prepared) -> Result<Vec<(Uuid, String)>, String> {
    let io = |e: std::io::Error| e.to_string();
    config::create_private_dir(dir).map_err(io)?;
    let secrets = prepared.secrets.take().unwrap_or_default();
    for (host, name, bytes) in &secrets.keys {
        let name = if safe_name(name) { name.as_str() } else { "key" };
        let path = dir.join(KEYS).join(format!("{host}-{name}"));
        config::create_private_dir(&dir.join(KEYS)).map_err(io)?;
        write_private(&path, bytes).map_err(io)?;
        if let Some(h) = prepared.config.ssh.iter_mut().find(|h| h.id == *host)
            && h.identity_file.as_ref().is_none_or(|p| !p.is_file())
        {
            h.identity_file = Some(path);
        }
    }
    for (name, bytes) in &prepared.files {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            config::create_private_dir(parent).map_err(io)?;
        }
        write_private(&path, bytes).map_err(io)?;
    }
    config::save_config_file(&dir.join("config.json"), &prepared.config).map_err(|e| format!("{e:#}"))?;
    if let Some(session) = &prepared.session {
        config::save(&dir.join("session.json"), session).map_err(|e| format!("{e:#}"))?;
    }
    Ok(secrets.passwords)
}

/// A file readable by the user only.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(bytes)
}


/// `time` as a zip entry's date, in local time (what unzip tools show); 1980, zip's earliest, if out of range.
pub fn zip_time(time: std::time::SystemTime) -> zip::DateTime {
    use chrono::{Datelike as _, Timelike as _};
    let t = chrono::DateTime::<chrono::Local>::from(time);
    zip::DateTime::from_date_and_time(
        u16::try_from(t.year()).unwrap_or(0),
        t.month() as u8,
        t.day() as u8,
        t.hour() as u8,
        t.minute() as u8,
        t.second() as u8,
    )
    .unwrap_or_default()
}

/// What an export of `config` holds: its manifest, and the passwords and SSH keys if `secrets`.
/// (`tabs`: how many are open, in every window.) The files on disk must be up to date.
pub fn snapshot(config: &Config, tabs: usize, secrets: bool) -> (Manifest, Option<Secrets>) {
    let secrets = secrets.then(|| {
        let ids = config.ssh.iter().filter(|h| h.password_saved).map(|h| h.id).chain(config.databases.iter().filter(|d| d.password_saved).map(|d| d.id)).chain(config.settings.subsonic.password_saved.then_some(crate::subsonic::PASSWORD_ID));
        let passwords = ids.filter_map(|id| Some((id, crate::ssh::load_password(id)?))).collect();
        let keys = config
            .ssh
            .iter()
            .filter_map(|h| {
                let path = h.identity_file.as_ref()?;
                let name = path.file_name()?.to_string_lossy().into_owned();
                Some((h.id, name, std::fs::read(crate::ssh::expand_home(path)).ok()?))
            })
            .collect();
        Secrets { passwords, keys }
    });
    let manifest = Manifest {
        format: FORMAT,
        version: update::VERSION.to_owned(),
        os: os_id().to_owned(),
        created: chrono::Local::now().timestamp(),
        secrets: secrets.is_some(),
        hosts: config.ssh.len(),
        databases: config.databases.len(),
        profiles: config.profiles.len(),
        tabs,
        auto: false,
    };
    (manifest, secrets)
}

/// The automatic backup of config folder `dir` started in the background, as `config` says (its
/// folder, how many kept, its password).
pub fn start_auto(config: &Config, tabs: usize) -> Option<std::thread::JoinHandle<Result<PathBuf, String>>> {
    let settings = config.settings.auto_backup.clone();
    let (folder, dir) = (settings.folder?, config::config_dir()?);
    let password = if settings.password_saved { crate::ssh::load_password(AUTO_PASSWORD_ID) } else { None };
    let (mut manifest, secrets) = snapshot(config, tabs, password.is_some());
    manifest.auto = true;
    Some(std::thread::spawn(move || write_auto(&dir, &folder, &manifest, secrets.as_ref().zip(password.as_deref()), settings.keep)))
}

/// The last automatic backup in `folder`: when, where.
pub fn last_auto(folder: &Path) -> Option<(chrono::DateTime<chrono::Local>, PathBuf)> {
    auto_backups(folder).into_iter().next().map(|(_, path)| {
        let when = std::fs::metadata(&path).and_then(|m| m.modified()).map(chrono::DateTime::from).unwrap_or_else(|_| chrono::Local::now());
        (when, path)
    })
}

/// Replaces the whole configuration folder by the export at `path` (the current one moved aside, as
/// by a reset). The caller wrote nothing since and restarts after. An error before anything moved (a
/// wrong password, a damaged file) changed nothing.
pub fn import(path: &Path, manifest: &Manifest, password: &str, t: &Strings) -> Result<(), String> {
    let mut prepared = prepare(path, manifest, password, t)?;
    // A dev build trying an export of the installed app: not its open tabs (their programs and SSH
    // connections would run twice) nor its automatic backup (written beside the installed app's).
    if !config::OFFICIAL {
        prepared.session = None;
        prepared.config.settings.auto_backup = config::AutoBackup { asked: true, ..Default::default() };
    }
    let dir = config::config_dir().ok_or("no config folder")?;
    let backup = config::erase_all().map_err(|e| e.to_string())?;
    let saved = write_import(&dir, prepared).and_then(|passwords| {
        for (id, password) in passwords {
            crate::ssh::save_password(id, &password).map_err(|e| e.to_string())?;
        }
        Ok(())
    });
    if let Err(e) = saved {
        let aside = backup.map(|b| format!("\n{}", b.display())).unwrap_or_default();
        return Err(format!("{e}{aside}"));
    }
    crate::log::info(&format!("configuration imported from {} (made on {} by Ronnie {})", path.display(), manifest.os, manifest.version));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;

    #[test]
    fn seals_with_the_password() {
        let sealed = seal(b"secret", "correct horse").unwrap();
        assert_eq!(open(&sealed, "correct horse").as_deref(), Some(&b"secret"[..]));
        assert_eq!(open(&sealed, "wrong"), None);
    }

    #[test]
    fn exports_and_imports_from_another_system() {
        let base = std::env::temp_dir().join(format!("ronnie-backup-{}", std::process::id()));
        let (from, to) = (base.join("from"), base.join("to"));
        std::fs::create_dir_all(from.join("history")).unwrap();
        std::fs::create_dir_all(from.join("shell")).unwrap();
        let host = Uuid::new_v4();
        let profile = Uuid::new_v4();
        let config = format!(
            r#"{{"theme": "ronnie", "shortcuts": {{"new_tab": "Cmd+Y"}}, "sheep": false,
                "profiles": [{{"id": "{profile}", "name": "web", "layout": {{"type": "pane", "cwd": "/Users/me/web"}}}}],
                "ssh": [{{"id": "{host}", "name": "srv", "host": "srv.example", "identity_file": "/nowhere/id_ed25519", "password_saved": true, "sftp_local": "/Users/me"}}]}}"#
        );
        std::fs::write(from.join("config.json"), config).unwrap();
        std::fs::write(from.join("history/abc"), "ls\n").unwrap();
        std::fs::write(from.join("track.json"), r#"{"projects": []}"#).unwrap();
        std::fs::create_dir_all(from.join("track-files/p1")).unwrap();
        std::fs::write(from.join("track-files/p1/f1"), "PDF").unwrap();
        std::fs::create_dir_all(from.join("ssh-claude/h/projects/-root")).unwrap();
        std::fs::write(from.join("ssh-claude/h/projects/-root/c.jsonl"), "{}").unwrap();
        std::fs::write(from.join("shell/zshrc"), "not exported").unwrap();
        let secrets = Secrets { passwords: vec![(host, "pw".into())], keys: vec![(host, "id_ed25519".into(), b"KEY".to_vec())] };
        let manifest = Manifest { format: FORMAT, version: "0".into(), os: if os_id() == "windows" { "macos" } else { "windows" }.into(), created: 0, secrets: true, hosts: 1, databases: 0, profiles: 1, tabs: 0, auto: false };
        let zip = base.join("export.zip");
        write_export(&from, &zip, &manifest, Some((&secrets, "longpassword"))).unwrap();

        let mut archive = open_zip(&zip).unwrap();
        let year = archive.by_name("history/abc").unwrap().last_modified().unwrap().year();
        assert!(year > 2020, "the entries are dated, not left in 1980");
        drop(archive);

        let t = crate::i18n::Lang::En.strings();
        let read = read_manifest(&zip, t).unwrap();
        assert!(read.secrets && read.other_os());
        assert!(prepare(&zip, &read, "nope", t).is_err(), "a wrong password changes nothing");
        let prepared = prepare(&zip, &read, "longpassword", t).unwrap();
        assert_eq!(prepared.config.settings.shortcuts, config::Shortcuts::default());
        // The settings come along.
        assert!(!prepared.config.settings.sheep);
        assert_eq!(prepared.config.profiles[0].tab.layout.cwds(), vec![None]);
        assert!(prepared.config.ssh[0].sftp_local.is_none());
        let passwords = write_import(&to, prepared).unwrap();
        assert_eq!(passwords, vec![(host, "pw".to_owned())]);
        assert_eq!(std::fs::read_to_string(to.join("history/abc")).unwrap(), "ls\n");
        // The tracking and the conversations, sub-folders and all.
        assert_eq!(std::fs::read_to_string(to.join("track.json")).unwrap(), r#"{"projects": []}"#);
        assert_eq!(std::fs::read_to_string(to.join("track-files/p1/f1")).unwrap(), "PDF");
        assert_eq!(std::fs::read_to_string(to.join("ssh-claude/h/projects/-root/c.jsonl")).unwrap(), "{}");
        assert!(!to.join("shell").exists());
        let imported = Config::from_json(&std::fs::read_to_string(to.join("config.json")).unwrap()).unwrap();
        let key = imported.ssh[0].identity_file.clone().unwrap();
        assert!(key.starts_with(to.join(KEYS)));
        assert_eq!(std::fs::read(key).unwrap(), b"KEY");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn automatic_backups_keep_the_newest_and_bring_back_their_password() {
        let base = std::env::temp_dir().join(format!("ronnie-auto-backup-{}", std::process::id()));
        let (dir, folder) = (base.join("config"), base.join("Nextcloud"));
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = |auto| Manifest { format: FORMAT, version: "0".into(), os: os_id().into(), created: 0, secrets: true, hosts: 0, databases: 0, profiles: 0, tabs: 0, auto };
        std::fs::write(dir.join("config.json"), r#"{"auto_backup": {"folder": "/x", "keep": 2, "password_saved": true}}"#).unwrap();
        std::fs::write(dir.join("claude-worklog.json"), "{}").unwrap();
        let secrets = Secrets::default();
        assert!(write_auto(&dir, &folder, &manifest(true), Some((&secrets, "longpassword")), 2).is_err(), "a missing folder isn't made");

        std::fs::create_dir_all(&folder).unwrap();
        for day in ["2026-01-01", "2026-01-02", "2026-01-03"] {
            std::fs::write(folder.join(format!("{AUTO_PREFIX}{day}.zip")), "").unwrap();
        }
        std::fs::write(folder.join("other.zip"), "").unwrap();
        let out = write_auto(&dir, &folder, &manifest(true), Some((&secrets, "longpassword")), 2).unwrap();
        let mut left: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        let mut kept = vec![format!("{AUTO_PREFIX}2026-01-03.zip"), out.file_name().unwrap().to_string_lossy().into_owned(), "other.zip".to_owned()];
        kept.sort();
        assert_eq!(left, kept, "the two newest, the other files left alone, no temporary file");

        let t = crate::i18n::Lang::En.strings();
        let read = read_manifest(&out, t).unwrap();
        let prepared = prepare(&out, &read, "longpassword", t).unwrap();
        assert!(prepared.config.settings.auto_backup.password_saved);
        assert_eq!(prepared.secrets.as_ref().unwrap().passwords, vec![(AUTO_PASSWORD_ID, "longpassword".to_owned())]);
        assert!(prepared.files.iter().any(|(name, _)| name == "claude-worklog.json"));
        // A manual export's password may not be the backup one.
        let manual = base.join("manual.zip");
        write_export(&dir, &manual, &manifest(false), Some((&secrets, "longpassword"))).unwrap();
        let prepared = prepare(&manual, &read_manifest(&manual, t).unwrap(), "longpassword", t).unwrap();
        assert!(!prepared.config.settings.auto_backup.password_saved);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_backup_is_due_once_the_period_is_over() {
        let folder = std::env::temp_dir().join(format!("ronnie-auto-due-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(auto_due(&folder, config::BackupEvery::Week), "none yet");
        let three_days_ago = chrono::Local::now().date_naive() - chrono::Days::new(3);
        std::fs::write(folder.join(auto_name(three_days_ago)), "").unwrap();
        assert!(auto_due(&folder, config::BackupEvery::Day));
        assert!(!auto_due(&folder, config::BackupEvery::Week));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn folder_entries_stay_inside() {
        assert!(folder_entry("track-files/p1/f1") && folder_entry("history/abc"));
        assert!(!folder_entry("track-files/../config.json") && !folder_entry("shell/zshrc") && !folder_entry("track-files"));
        assert!(!folder_entry("ssh-claude/a/b/c/d/e/f"), "too deep");
    }
}
