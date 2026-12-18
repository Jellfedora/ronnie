//! Updates from floor (the releases Ronnie's CI sends there, see floor's src/releases.js). A background
//! check finds a newer release; once the user accepts, the archive built for this platform is
//! downloaded, checked against its SHA-256 digest and its Ed25519 signature (made by the CI with a key
//! floor never sees: floor only carries the archives), and swapped in place of the running app, which
//! then restarts.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Target in the release archive names. macOS: Apple Silicon since 0.9.1 (up to 0.9.0, a universal
/// app, whose archive name the releases still carry for those versions).
pub(crate) const TARGET: &str = if cfg!(target_os = "macos") { "aarch64-apple-darwin" } else { env!("TARGET") };
pub(crate) const ARCHIVE_EXT: &str = if cfg!(windows) { "zip" } else { "tar.gz" };
/// The key the release archives are signed with (Ed25519, raw, base64); its private half is a secret of
/// Ronnie's CI (RONNIE_UPDATE_KEY), kept in ~/.ronnie-signing/update-ed25519.pem.
const UPDATE_KEY: &str = "nH6V6OBML6aG9YXBSyUH8hxvaWRzK0CjgvF0TA+f/jw=";
/// Refuse absurd downloads (the archive is a few tens of MB).
const MAX_DOWNLOAD: u64 = 300 * 1024 * 1024;

/// floor's latest release (GET /v1/ronnie/release).
#[derive(Deserialize)]
struct Release {
    version: String,
    assets: Vec<HostedAsset>,
}

#[derive(Deserialize)]
struct HostedAsset {
    name: String,
    /// Its path on floor.
    file: String,
    sha256: String,
    /// Ed25519, base64.
    signature: String,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Asset {
    browser_download_url: String,
    /// "sha256:<hex>", computed by floor.
    #[serde(default)]
    digest: Option<String>,
    /// Ronnie's archives: their Ed25519 signature (base64), checked before installing.
    #[serde(default)]
    signature: Option<String>,
}

#[derive(Clone)]
pub struct Available {
    pub version: String,
    /// The download page, with the release's news.
    pub url: String,
    asset: Asset,
}

#[derive(Clone, Default)]
pub enum State {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Available),
    Installing(String),
    /// Installed version, active after a restart.
    Installed(String),
    Failed(String),
}

/// Shared with the background threads doing the network work.
pub struct Updater {
    state: Arc<Mutex<State>>,
    /// Path of the running executable, read at startup: on Linux it points to a deleted file once replaced.
    exe: Option<PathBuf>,
    /// The AppImage file Ronnie runs from, if so: the update replaces it, not the (read-only) executable.
    appimage: Option<PathBuf>,
    /// Bytes downloaded so far, and how many there are (0: unknown).
    progress: Arc<Mutex<(u64, u64)>>,
}

/// The AppImage file this process runs from. Its runtime says so in APPIMAGE and APPDIR; a program
/// started from Ronnie's terminal inherits them, hence the check that the executable is in APPDIR.
pub fn appimage() -> Option<PathBuf> {
    let (file, dir) = (std::env::var_os("APPIMAGE")?, std::env::var_os("APPDIR")?);
    let exe = std::env::current_exe().ok()?;
    exe.starts_with(&dir).then(|| PathBuf::from(file))
}

/// Linux: the window's app id (Wayland) and class (X11), the name of Ronnie's .desktop file and icon.
pub const APP_ID: &str = "ronnie";

/// Run from an AppImage nothing integrated (AppImageLauncher, Gear Lever... do): its menu entry and
/// icon in ~/.local/share, so the desktop shows Ronnie's icon for its windows, not another app's.
/// Written again when the AppImage moved; left alone when already there.
#[cfg(target_os = "linux")]
pub fn integrate_appimage() {
    let Some(file) = appimage() else { return };
    let Some(data) = directories::BaseDirs::new().map(|d| d.data_dir().to_path_buf()) else { return };
    let apps = data.join("applications");
    let file = file.display().to_string();
    // Another integration of this AppImage (its own .desktop pointing at it): nothing to add.
    let ours = apps.join(format!("{APP_ID}.desktop"));
    let others = std::fs::read_dir(&apps).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| *p != ours && p.extension().is_some_and(|x| x == "desktop"));
    if others.filter_map(|p| std::fs::read_to_string(p).ok()).any(|text| text.contains(&file)) {
        return;
    }
    let quoted = format!("\"{}\"", file.replace('\\', "\\\\").replace('"', "\\\"").replace('`', "\\`").replace('$', "\\$").replace('%', "%%"));
    let icon = data.join("icons/hicolor/512x512/apps").join(format!("{APP_ID}.png"));
    // The icon by its path, not its name: some docks (Deepin) don't look for it in ~/.local/share/icons.
    let entry = include_str!("../packaging/linux/ronnie.desktop")
        .replace("Exec=ronnie", &format!("Exec={quoted}"))
        .replace("Icon=ronnie", &format!("Icon={}", icon.display()));
    let write = |path: &Path, bytes: &[u8]| -> std::io::Result<()> {
        if std::fs::read(path).is_ok_and(|old| old == bytes) {
            return Ok(());
        }
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new("/")))?;
        std::fs::write(path, bytes)
    };
    let done = write(&icon, include_bytes!("../assets/icon/icon.png")).and_then(|()| write(&ours, entry.as_bytes()));
    if let Err(e) = done {
        crate::log::info(&format!("AppImage menu entry not written: {e}"));
    }
}

/// Release file for this platform: an AppImage replaces an AppImage, the archive the other installs.
fn asset_name(appimage: bool) -> String {
    if appimage { format!("Ronnie-{}.AppImage", std::env::consts::ARCH) } else { format!("ronnie-{TARGET}.{ARCHIVE_EXT}") }
}

impl Updater {
    pub fn new() -> Self {
        Self { state: Arc::default(), exe: std::env::current_exe().ok(), appimage: appimage(), progress: Arc::default() }
    }

    /// How far the download of an update went: bytes received, and the total (0: unknown).
    pub fn progress(&self) -> (u64, u64) {
        *self.progress.lock().unwrap()
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    pub fn busy(&self) -> bool {
        matches!(self.state(), State::Checking | State::Installing(_))
    }

    /// Looks for a newer release in the background.
    /// Once a version is installed (waiting for a restart), a newer one still gets offered: installed
    /// over it, rather than the restart bringing an already old version.
    pub fn check(&self, ctx: &crate::waker::Waker) {
        if self.busy() {
            return;
        }
        let installed = match self.state() {
            State::Installed(v) => Some(v),
            _ => None,
        };
        // An installed version stays shown while looking.
        if installed.is_none() {
            *self.state.lock().unwrap() = State::Checking;
        }
        let (state, ctx, appimage) = (self.state.clone(), ctx.clone(), self.appimage.is_some());
        thread::spawn(move || {
            let result = match (latest(appimage, installed.as_deref().unwrap_or(VERSION)), installed) {
                (Ok(Some(available)), _) => State::Available(available),
                (Ok(None) | Err(_), Some(v)) => State::Installed(v),
                (Ok(None), None) => State::UpToDate,
                (Err(e), None) => State::Failed(format!("{e:#}")),
            };
            *state.lock().unwrap() = result;
            ctx.request_repaint();
        });
    }

    /// Downloads and installs `available` in the background.
    pub fn install(&self, ctx: &crate::waker::Waker, available: Available) {
        let Some(exe) = self.exe.clone() else { return };
        *self.state.lock().unwrap() = State::Installing(available.version.clone());
        let (state, ctx, appimage) = (self.state.clone(), ctx.clone(), self.appimage.clone());
        let progress = Progress { shared: self.progress.clone(), ctx: ctx.clone() };
        *progress.shared.lock().unwrap() = (0, 0);
        thread::spawn(move || {
            let installed = match &appimage {
                Some(file) => replace_appimage(file, &available.asset, &progress),
                None => install(&exe, &available.asset, &progress),
            };
            let result = match installed {
                Ok(()) => State::Installed(available.version),
                Err(e) => State::Failed(format!("{e:#}")),
            };
            *state.lock().unwrap() = result;
            ctx.request_repaint();
        });
    }

    /// Starts the (updated) app again; the caller then closes this instance.
    pub fn relaunch(&self) -> Result<()> {
        if let Some(file) = &self.appimage {
            return start_after_exit(file, &[]);
        }
        let exe = self.exe.as_deref().context("unknown executable path")?;
        #[cfg(target_os = "macos")]
        if let Some(bundle) = app_bundle(exe) {
            return start_after_exit(Path::new("/usr/bin/open"), &[std::ffi::OsStr::new("-n"), bundle.as_os_str()]);
        }
        start_after_exit(exe, &[])
    }
}

/// Starts `program` once this process has quit (or after 10 s, if it lingers): started while this one
/// still runs, the new instance could be taken for it (macOS just brings the quitting app forward) or
/// find its files still in use.
#[cfg(unix)]
fn start_after_exit(program: &Path, args: &[&std::ffi::OsStr]) -> Result<()> {
    use std::os::unix::process::CommandExt;
    // Also notes in ronnie.log when it starts the new instance, and how long the old one took to quit.
    const SCRIPT: &str = r#"pid=$1; log=$2; shift 2; i=0
while kill -0 "$pid" 2>/dev/null && [ "$i" -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
[ -n "$log" ] && echo "$(date +%s) INFO restart: starting the new instance after $((i / 10)).$((i % 10)) s" >> "$log"
exec "$@""#;
    crate::log::info(&format!("restart: {} will start once this instance quits", program.display()));
    let log = crate::log::log_path().unwrap_or_default();
    let start = |launcher: &[&str]| {
        Command::new(launcher[0])
            .args(&launcher[1..])
            .args(["-c", SCRIPT, "sh", &std::process::id().to_string()])
            .arg(&log)
            .arg(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            // Its own process group: a signal to this app's group (its terminal closing...) spares it.
            .process_group(0)
            .spawn()
    };
    // Started as a systemd service (Deepin's launcher does so), every process left in it is killed when
    // this one quits, the waiting script too: it runs in a scope of its own.
    #[cfg(target_os = "linux")]
    if in_systemd_service() {
        match start(&["systemd-run", "--user", "--scope", "--collect", "--quiet", "--", "/bin/sh"]) {
            Ok(_) => return Ok(()),
            Err(e) => crate::log::info(&format!("restart: systemd-run not started ({e}), plain sh instead")),
        }
    }
    start(&["/bin/sh"]).with_context(|| format!("cannot start {}", program.display()))?;
    Ok(())
}

/// Whether this process runs in a systemd service (its cgroup, in /proc/self/cgroup, is a .service).
#[cfg(target_os = "linux")]
fn in_systemd_service() -> bool {
    std::fs::read_to_string("/proc/self/cgroup").is_ok_and(|text| text.lines().any(|line| line.trim_end().ends_with(".service")))
}

#[cfg(not(unix))]
fn start_after_exit(program: &Path, args: &[&std::ffi::OsStr]) -> Result<()> {
    Command::new(program).args(args).spawn()?;
    Ok(())
}

/// The latest release, if it is newer than this build and has an archive for this platform.
/// An HTTP client that gives up on a stalled connection instead of waiting forever.
pub(crate) fn agent(total: Duration) -> ureq::Agent {
    ureq::config::Config::builder().timeout_connect(Some(Duration::from_secs(15))).timeout_global(Some(total)).build().new_agent()
}

/// The latest release, if it is newer than this build. A release without an archive for this platform
/// is an error (reported) rather than "up to date".
/// The release on floor, if newer than `current`.
fn latest(appimage: bool, current: &str) -> Result<Option<Available>> {
    let base = crate::floor::url().context("no floor to update from")?;
    let release: Release = agent(Duration::from_secs(30))
        .get(format!("{base}/v1/ronnie/release"))
        .header("User-Agent", concat!("ronnie/", env!("CARGO_PKG_VERSION")))
        .call()
        .context("floor unreachable")?
        .body_mut()
        .read_json()?;
    let version = release.version.trim_start_matches('v').to_owned();
    if !is_newer(&version, current) {
        return Ok(None);
    }
    let name = asset_name(appimage);
    let hosted = release.assets.into_iter().find(|a| a.name == name).with_context(|| format!("version {version} has no {name} archive"))?;
    let asset = Asset { browser_download_url: format!("{base}/{}", hosted.file.trim_start_matches('/')), digest: Some(format!("sha256:{}", hosted.sha256)), signature: Some(hosted.signature) };
    Ok(Some(Available { version, url: crate::floor::site().unwrap_or(base), asset }))
}

/// Whether `bytes` carry this signature (base64) by Ronnie's release key.
fn signed(bytes: &[u8], signature: &str) -> bool {
    use base64::Engine as _;
    let engine = base64::engine::general_purpose::STANDARD;
    let (Ok(key), Ok(signature)) = (engine.decode(UPDATE_KEY), engine.decode(signature.trim())) else { return false };
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(bytes, &signature).is_ok()
}

/// (major, minor, patch, is a pre-release such as "1.2.0-beta").
fn parse_version(v: &str) -> Option<(u64, u64, u64, bool)> {
    let (core, pre) = match v.split_once(['-', '+']) {
        Some((core, rest)) => (core, v.as_bytes()[core.len()] == b'-' && !rest.is_empty()),
        None => (v, false),
    };
    let mut parts = core.split('.').map(str::parse::<u64>);
    Some((parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?, pre))
}

pub(crate) fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        // Same numbers: the final release is newer than its pre-releases.
        (Some((a, b, c, pa)), Some((x, y, z, px))) => (a, b, c) > (x, y, z) || ((a, b, c) == (x, y, z) && px && !pa),
        _ => false,
    }
}

/// Where a download says how far it went (and wakes the window up to show it).
pub(crate) struct Progress {
    pub shared: Arc<Mutex<(u64, u64)>>,
    pub ctx: crate::waker::Waker,
}

pub(crate) fn download(asset: &Asset, progress: &Progress) -> Result<Vec<u8>> {
    use std::io::Read as _;
    // Without GitHub's digest the archive can't be checked: don't install it.
    let expected = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).context("the release publishes no SHA-256 digest for its archive")?;
    let mut response = agent(Duration::from_secs(900))
        .get(&asset.browser_download_url)
        .header("User-Agent", concat!("ronnie/", env!("CARGO_PKG_VERSION")))
        .call()
        .context("download failed")?;
    let total: u64 = response.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut reader = response.body_mut().with_config().limit(MAX_DOWNLOAD).reader();
    let mut bytes = Vec::with_capacity(total.min(MAX_DOWNLOAD) as usize);
    let mut buf = vec![0u8; 64 * 1024];
    let mut shown = std::time::Instant::now();
    loop {
        let n = reader.read(&mut buf).context("download failed")?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
        if shown.elapsed() > Duration::from_millis(200) {
            shown = std::time::Instant::now();
            *progress.shared.lock().unwrap() = (bytes.len() as u64, total);
            progress.ctx.request_repaint();
        }
    }
    *progress.shared.lock().unwrap() = (bytes.len() as u64, total);
    let actual: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if !actual.eq_ignore_ascii_case(expected) {
        bail!("the downloaded archive is corrupted (SHA-256 mismatch)");
    }
    Ok(bytes)
}

fn install(exe: &Path, asset: &Asset, progress: &Progress) -> Result<()> {
    let archive = download(asset, progress)?;
    // Signed by Ronnie's CI, or not installed (whoever serves the archive).
    let signature = asset.signature.as_deref().context("the release has no signature for its archive")?;
    if !signed(&archive, signature) {
        bail!("the archive's signature is not Ronnie's: not installed");
    }
    #[cfg(target_os = "macos")]
    if let Some(bundle) = app_bundle(exe) {
        return replace_bundle(&bundle, &archive);
    }
    let staging = tempdir(exe.parent().context("unknown executable directory")?)?;
    let result = (|| {
        extract(&archive, &staging)?;
        let name = if cfg!(windows) { "ronnie.exe" } else { "ronnie" };
        let new = find(&staging, name).with_context(|| format!("{name} absent de l'archive"))?;
        self_replace::self_replace(&new).context("could not replace the executable")
    })();
    let _ = std::fs::remove_dir_all(&staging);
    result
}

/// Writes the new AppImage next to the running one, then renames it over: the running app keeps its
/// (still mounted) old file until it quits.
fn replace_appimage(file: &Path, asset: &Asset, progress: &Progress) -> Result<()> {
    let bytes = download(asset, progress)?;
    // Signed by Ronnie's CI, as the archives are (floor gives the digest: it can't vouch for itself).
    let signature = asset.signature.as_deref().context("the release has no signature for its AppImage")?;
    if !signed(&bytes, signature) {
        bail!("the AppImage's signature is not Ronnie's: not installed");
    }
    let dir = file.parent().context("unknown AppImage directory")?;
    let name = file.file_name().context("unknown AppImage name")?.to_string_lossy();
    let temp = dir.join(format!(".{name}.update-{}", std::process::id()));
    let result = (|| {
        let mut out = std::fs::File::create(&temp).with_context(|| format!("cannot write in {}", dir.display()))?;
        std::io::Write::write_all(&mut out, &bytes)?;
        out.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755))?;
        }
        std::fs::rename(&temp, file).with_context(|| format!("impossible de remplacer {}", file.display()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// A fresh directory next to `near` (same filesystem, so moves are renames).
fn tempdir(near: &Path) -> Result<PathBuf> {
    let dir = near.join(format!(".ronnie-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).with_context(|| format!("cannot write in {}", near.display()))?;
    Ok(dir)
}

pub(crate) fn extract(archive: &[u8], into: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        zip::ZipArchive::new(std::io::Cursor::new(archive))?.extract(into)?;
    }
    #[cfg(not(windows))]
    {
        tar::Archive::new(flate2::read::GzDecoder::new(archive)).unpack(into)?;
    }
    Ok(())
}

/// First file or directory called `name` under `dir`.
pub(crate) fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if entry.file_name() == name {
            return Some(path);
        }
        if path.is_dir() {
            if let Some(found) = find(&path, name) {
                return Some(found);
            }
        }
    }
    None
}

/// The `.app` bundle containing `exe`, when running from one. Downloaded and opened where it landed,
/// macOS runs it from a read-only copy (App Translocation, under /private/var/folders): the bundle
/// given is then the one the user has, so the update replaces it (and, not quarantined, the new one
/// runs from there).
#[cfg(target_os = "macos")]
fn app_bundle(exe: &Path) -> Option<PathBuf> {
    let bundle = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf)?;
    if !bundle.components().any(|c| c.as_os_str() == "AppTranslocation") {
        return Some(bundle);
    }
    let original = untranslocated(&bundle);
    crate::log::info(&format!("translocated app: {} -> {original:?}", bundle.display()));
    Some(original.unwrap_or(bundle))
}

/// Where a translocated bundle really is (Security framework, as Sparkle asks it).
#[cfg(target_os = "macos")]
fn untranslocated(bundle: &Path) -> Option<PathBuf> {
    use objc2::rc::Retained;
    use objc2_foundation::{NSString, NSURL};
    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        fn SecTranslocateCreateOriginalPathForURL(translocated: *const NSURL, error: *mut *const std::ffi::c_void) -> *mut NSURL;
    }
    let url = NSURL::fileURLWithPath(&NSString::from_str(&bundle.to_string_lossy()));
    // SAFETY: CFURL and NSURL are toll-free bridged; the result is owned (+1), released by `Retained`.
    let original = unsafe { Retained::from_raw(SecTranslocateCreateOriginalPathForURL(&*url, std::ptr::null_mut()))? };
    let path = PathBuf::from(original.path()?.to_string());
    (path != bundle).then_some(path)
}

/// Swaps the whole bundle (executable, Info.plist, icon), rolling back if the new one can't be moved in.
#[cfg(target_os = "macos")]
fn replace_bundle(bundle: &Path, archive: &[u8]) -> Result<()> {
    let parent = bundle.parent().context("unknown application directory")?;
    let staging = tempdir(parent)?;
    let result = (|| {
        extract(archive, &staging)?;
        let new = find(&staging, "Ronnie.app").context("Ronnie.app missing from the archive")?;
        let old = staging.join("previous.app");
        std::fs::rename(bundle, &old).with_context(|| format!("impossible de remplacer {}", bundle.display()))?;
        if let Err(e) = std::fs::rename(&new, bundle) {
            let _ = std::fs::rename(&old, bundle);
            return Err(e).context("could not install the new version");
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&staging);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn untranslocated_leaves_plain_bundles() {
        assert_eq!(untranslocated(Path::new("/System/Applications/Calculator.app")), None);
        assert_eq!(app_bundle(Path::new("/Applications/Ronnie.app/Contents/MacOS/ronnie")), Some(PathBuf::from("/Applications/Ronnie.app")));
    }

    /// A signature made by the release key (openssl pkeyutl -sign -rawin, as the CI does): good for
    /// these bytes only.
    #[test]
    fn checks_the_signature() {
        let sig = "ZqJjpCCzVHq6qH9cAzP6P1PsG6Zu5xLwEkEk1Wh0raoqP+RJQ/cnDX2etEfZeIBaefpT5WH80LKFgdzZgluEDg==";
        assert!(signed(b"ronnie update test", sig));
        assert!(!signed(b"ronnie update tesT", sig));
        assert!(!signed(b"ronnie update test", "pas du base64 !"));
        assert!(!signed(b"ronnie update test", &sig.replace('A', "B")));
    }

    /// The whole way, on a floor running (RONNIE_FLOOR_URL) where a release 99.0.0 for this system
    /// was published, signed: found, downloaded, its digest and signature checked.
    #[test]
    #[ignore = "needs a floor running, at RONNIE_FLOOR_URL, with a signed release 99.0.0"]
    fn updates_from_floor() {
        let available = latest(false, VERSION).unwrap().expect("a newer release");
        assert_eq!(available.version, "99.0.0");
        let progress = Progress { shared: Arc::new(Mutex::new((0, 0))), ctx: crate::waker::Waker::default() };
        let bytes = download(&available.asset, &progress).unwrap();
        assert!(signed(&bytes, available.asset.signature.as_deref().unwrap()));
        assert!(available.url.ends_with("/download"));
    }

    #[test]
    fn compares_versions() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("1.0.0", "0.10.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
        assert!(!is_newer("garbage", "0.1.0"));
        assert!(is_newer("0.2.0", "0.2.0-beta.1"), "final after its pre-release");
        assert!(!is_newer("0.2.0-beta.1", "0.2.0"));
        assert!(is_newer("0.2.1", "0.2.0+build5"));
    }

    #[test]
    fn finds_nested_file() {
        let dir = std::env::temp_dir().join(format!("ronnie-find-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("a/b/ronnie"), b"x").unwrap();
        assert_eq!(find(&dir, "ronnie"), Some(dir.join("a/b/ronnie")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
