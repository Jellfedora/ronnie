//! Knocks on the MacBook: a sequence of taps of the user's own, recorded once in the settings, brings
//! Ronnie to the front (started if it wasn't).
//!
//! The accelerometer of Apple Silicon MacBooks (behind Apple's SPU, through IOKit HID) only sends its
//! readings to root. So a small system service (launchd), installed with the administrator's password when
//! the setting is turned on, reads it: `ronnie knock-sensor`, run from a copy of this program kept by root
//! (/Library/PrivilegedHelperTools), finds the taps and matches each sequence against the user's (in
//! knock.json, written by Ronnie in its folder). While Ronnie records a sequence, it is connected to the
//! service's socket, which then sends it the taps instead of matching them.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::config::Knock;

const LABEL: &str = "com.jellfedora.ronnie.knock";
const HELPER: &str = "/Library/PrivilegedHelperTools/com.jellfedora.ronnie.knock";
const PLIST: &str = "/Library/LaunchDaemons/com.jellfedora.ronnie.knock.plist";
const SOCKET: &str = "/var/run/com.jellfedora.ronnie.knock.sock";

/// How far a sequence played may be from the one recorded (a share of each gap), by level: strict,
/// normal, loose.
pub fn tolerance(level: u8) -> f64 {
    [0.18, 0.28, 0.40][level.min(2) as usize]
}

/// The jolt a tap must give (in g), by sensitivity, 1 (strong taps only) to 5 (light ones).
pub fn threshold(level: u8) -> f64 {
    [0.25, 0.16, 0.10, 0.07, 0.045][(level.clamp(1, 5) - 1) as usize]
}

/// Whether `taps` (the gaps between the taps, in milliseconds) play `pattern` (the same, recorded): as
/// many taps, about the same tempo, and each gap in proportion, within `tol`.
pub fn matches(pattern: &[u32], taps: &[u32], tol: f64) -> bool {
    if pattern.is_empty() || pattern.len() != taps.len() {
        return false;
    }
    let total = |v: &[u32]| v.iter().map(|&g| g as f64).sum::<f64>();
    let (recorded, played) = (total(pattern), total(taps));
    if recorded <= 0.0 {
        return false;
    }
    // Played a little faster or slower: the tempo is let go more than the rhythm.
    let tempo = played / recorded;
    if (tempo - 1.0).abs() > tol * 1.5 {
        return false;
    }
    pattern.iter().zip(taps).all(|(&p, &t)| {
        let (p, t) = (p as f64, t as f64 / tempo);
        (t - p).abs() <= tol * p + 40.0
    })
}

/// The silence that ends a sequence (seconds): longer than its longest gap, played slowly.
fn end_gap(pattern: &[u32]) -> f64 {
    let longest = pattern.iter().copied().max().unwrap_or(0) as f64 / 1000.0;
    (longest * 1.6).clamp(0.9, 2.5)
}

/// While recording: the silence that ends the sequence.
pub const RECORD_END: Duration = Duration::from_millis(1600);

/// The taps in the accelerometer's readings: a jolt above the threshold, away from the slow changes
/// (gravity, the Mac tilted); the ringing after it is part of the same tap.
pub struct Detector {
    mean: [f64; 3],
    seen: u32,
    /// The last reading above the threshold.
    last: f64,
    threshold: f64,
}

impl Detector {
    pub fn new(threshold: f64) -> Self {
        Self { mean: [0.0; 3], seen: 0, last: f64::NEG_INFINITY, threshold }
    }

    /// A reading `a` (in g) at `t` seconds: whether a tap starts there.
    pub fn sample(&mut self, t: f64, a: [f64; 3]) -> bool {
        // The first readings: the resting position.
        if self.seen < 200 {
            for (m, v) in self.mean.iter_mut().zip(a) {
                *m = if self.seen == 0 { v } else { *m * 0.95 + v * 0.05 };
            }
            self.seen += 1;
            return false;
        }
        let jolt = self.mean.iter().zip(a).map(|(m, v)| (v - m).powi(2)).sum::<f64>().sqrt();
        for (m, v) in self.mean.iter_mut().zip(a) {
            *m += (v - *m) * 0.02;
        }
        if jolt <= self.threshold {
            return false;
        }
        let new = t - self.last > 0.12;
        self.last = t;
        new
    }
}

/// The taps of a sequence, until a silence ends it.
#[derive(Default)]
pub struct Sequence {
    taps: Vec<f64>,
}

impl Sequence {
    pub fn push(&mut self, t: f64) {
        self.taps.push(t);
    }

    /// At `now` (seconds), after a silence of `gap`: the sequence's gaps (milliseconds), if it has two taps
    /// or more.
    pub fn ended(&mut self, now: f64, gap: f64) -> Option<Vec<u32>> {
        let last = *self.taps.last()?;
        if now - last < gap {
            return None;
        }
        let taps = std::mem::take(&mut self.taps);
        let gaps: Vec<u32> = taps.windows(2).map(|w| ((w[1] - w[0]) * 1000.0).round() as u32).collect();
        (!gaps.is_empty()).then_some(gaps)
    }
}

// ——— IOKit ———

mod ffi {
    #![allow(non_upper_case_globals)]
    use std::ffi::{c_char, c_void};

    pub type CFTypeRef = *const c_void;
    pub type IoObject = u32;
    pub type ReportCallback = extern "C" fn(*mut c_void, i32, *mut c_void, u32, u32, *mut u8, isize);

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        pub static kCFAllocatorDefault: CFTypeRef;
        pub static kCFRunLoopDefaultMode: CFTypeRef;
        pub fn CFStringCreateWithCString(alloc: CFTypeRef, s: *const c_char, encoding: u32) -> CFTypeRef;
        pub fn CFNumberCreate(alloc: CFTypeRef, kind: isize, value: *const c_void) -> CFTypeRef;
        pub fn CFNumberGetValue(number: CFTypeRef, kind: isize, value: *mut c_void) -> bool;
        pub fn CFGetTypeID(cf: CFTypeRef) -> usize;
        pub fn CFNumberGetTypeID() -> usize;
        pub fn CFRelease(cf: CFTypeRef);
        pub fn CFRunLoopGetCurrent() -> CFTypeRef;
        pub fn CFRunLoopRunInMode(mode: CFTypeRef, seconds: f64, once: bool) -> i32;
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        pub fn IOServiceMatching(name: *const c_char) -> *mut c_void;
        pub fn IOServiceGetMatchingServices(port: u32, matching: *mut c_void, iterator: *mut IoObject) -> i32;
        pub fn IOIteratorNext(iterator: IoObject) -> IoObject;
        pub fn IOObjectRelease(object: IoObject) -> i32;
        pub fn IORegistryEntryCreateCFProperty(entry: IoObject, key: CFTypeRef, alloc: CFTypeRef, options: u32) -> CFTypeRef;
        pub fn IORegistryEntrySetCFProperty(entry: IoObject, key: CFTypeRef, value: CFTypeRef) -> i32;
        pub fn IOHIDDeviceCreate(alloc: CFTypeRef, service: IoObject) -> CFTypeRef;
        pub fn IOHIDDeviceOpen(device: CFTypeRef, options: u32) -> i32;
        pub fn IOHIDDeviceRegisterInputReportCallback(device: CFTypeRef, report: *mut u8, length: isize, callback: ReportCallback, context: *mut c_void);
        pub fn IOHIDDeviceScheduleWithRunLoop(device: CFTypeRef, run_loop: CFTypeRef, mode: CFTypeRef);
    }

    pub const UTF8: u32 = 0x0800_0100;
    pub const SINT32: isize = 3;
}

fn cf_string(s: &str) -> ffi::CFTypeRef {
    let c = std::ffi::CString::new(s).unwrap_or_default();
    unsafe { ffi::CFStringCreateWithCString(ffi::kCFAllocatorDefault, c.as_ptr(), ffi::UTF8) }
}

fn int_property(service: ffi::IoObject, key: &str) -> Option<i32> {
    unsafe {
        let key = cf_string(key);
        let value = ffi::IORegistryEntryCreateCFProperty(service, key, ffi::kCFAllocatorDefault, 0);
        ffi::CFRelease(key);
        if value.is_null() {
            return None;
        }
        let mut n = 0i32;
        let ok = ffi::CFGetTypeID(value) == ffi::CFNumberGetTypeID() && ffi::CFNumberGetValue(value, ffi::SINT32, (&raw mut n).cast());
        ffi::CFRelease(value);
        ok.then_some(n)
    }
}

/// The services of an IOKit class.
fn services(class: &str) -> Vec<ffi::IoObject> {
    let name = std::ffi::CString::new(class).unwrap_or_default();
    let mut iterator = 0;
    let mut found = Vec::new();
    unsafe {
        if ffi::IOServiceGetMatchingServices(0, ffi::IOServiceMatching(name.as_ptr()), &mut iterator) != 0 {
            return found;
        }
        loop {
            let service = ffi::IOIteratorNext(iterator);
            if service == 0 {
                break;
            }
            found.push(service);
        }
        ffi::IOObjectRelease(iterator);
    }
    found
}

/// The accelerometer's service (Apple's vendor page, usage 3), if this Mac has one.
fn accelerometer() -> Option<ffi::IoObject> {
    let mut found = None;
    for service in services("AppleSPUHIDDevice") {
        if found.is_none() && int_property(service, "PrimaryUsagePage") == Some(0xFF00) && int_property(service, "PrimaryUsage") == Some(3) {
            found = Some(service);
        } else {
            unsafe { ffi::IOObjectRelease(service) };
        }
    }
    found
}

/// Whether this Mac has the accelerometer (MacBooks with an M2 or later, or an M1 Pro): looked up once.
pub fn available() -> bool {
    static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| {
        accelerometer().map(|s| unsafe { ffi::IOObjectRelease(s) }).is_some()
    })
}

// ——— The service (root) ———

/// Started by launchd: `ronnie knock-sensor <knock.json> <Ronnie's app>`.
pub fn is_sensor_call() -> bool {
    std::env::args().nth(1).as_deref() == Some("knock-sensor")
}

struct Sensor {
    detector: Detector,
    sequence: Sequence,
    knock: Knock,
    settings: PathBuf,
    modified: Option<std::time::SystemTime>,
    checked: f64,
    start: Instant,
    clients: Arc<Mutex<Vec<UnixStream>>>,
    app: String,
}

impl Sensor {
    /// The user's settings read again when Ronnie changed them.
    fn reload(&mut self) {
        let modified = std::fs::metadata(&self.settings).and_then(|m| m.modified()).ok();
        if modified == self.modified {
            return;
        }
        self.modified = modified;
        self.knock = std::fs::read(&self.settings).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        self.detector.threshold = threshold(self.knock.sensitivity);
    }

    fn reading(&mut self, a: [f64; 3]) {
        let t = self.start.elapsed().as_secs_f64();
        if t - self.checked > 1.0 {
            self.checked = t;
            self.reload();
        }
        let tap = self.detector.sample(t, a);
        let mut clients = self.clients.lock().unwrap_or_else(|p| p.into_inner());
        // Ronnie records: the taps are its.
        if !clients.is_empty() {
            if tap {
                let line = format!("{}\n", (t * 1000.0) as u64);
                clients.retain_mut(|c| c.write_all(line.as_bytes()).is_ok());
            }
            self.sequence = Sequence::default();
            return;
        }
        drop(clients);
        if tap {
            self.sequence.push(t);
        }
        if self.knock.pattern.is_empty() {
            return;
        }
        if let Some(gaps) = self.sequence.ended(t, end_gap(&self.knock.pattern))
            && matches(&self.knock.pattern, &gaps, tolerance(self.knock.tolerance))
        {
            bring_ronnie(&self.app);
        }
    }
}

/// Ronnie to the front of the user's session (started if it wasn't).
fn bring_ronnie(app: &str) {
    use std::os::unix::fs::MetadataExt;
    let Ok(console) = std::fs::metadata("/dev/console") else { return };
    let uid = console.uid().to_string();
    let mut command = std::process::Command::new("/bin/launchctl");
    command.args(["asuser", &uid, "/usr/bin/open"]);
    if app.ends_with(".app") {
        command.arg(app);
    } else {
        command.args(["-a", "Ronnie"]);
    }
    std::thread::spawn(move || {
        let _ = command.status();
    });
}

extern "C" fn on_report(context: *mut std::ffi::c_void, _: i32, _: *mut std::ffi::c_void, _: u32, _: u32, report: *mut u8, length: isize) {
    if context.is_null() || report.is_null() || length != 22 {
        return;
    }
    let data = unsafe { std::slice::from_raw_parts(report, 22) };
    let axis = |i: usize| i32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as f64 / 65536.0;
    let sensor = unsafe { &mut *context.cast::<Sensor>() };
    sensor.reading([axis(6), axis(10), axis(14)]);
}

pub fn run_sensor() {
    let args: Vec<String> = std::env::args().collect();
    let (Some(settings), Some(app)) = (args.get(2), args.get(3)) else {
        eprintln!("usage: ronnie knock-sensor <knock.json> <app>");
        return;
    };
    let Some(service) = accelerometer() else {
        // No accelerometer: launchd doesn't start it again (a successful exit).
        eprintln!("ronnie knock-sensor: no accelerometer");
        return;
    };
    // Ronnie, recording, gets the taps here.
    let clients: Arc<Mutex<Vec<UnixStream>>> = Arc::default();
    let _ = std::fs::remove_file(SOCKET);
    match UnixListener::bind(SOCKET) {
        Ok(listener) => {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(SOCKET, std::fs::Permissions::from_mode(0o666));
            let clients = clients.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    // Anyone may connect (Ronnie runs as the user): one that doesn't read is dropped at
                    // the next tap instead of blocking the readings.
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(20)));
                    clients.lock().unwrap_or_else(|p| p.into_inner()).push(stream);
                }
            });
        }
        Err(e) => eprintln!("ronnie knock-sensor: {SOCKET}: {e}"),
    }
    let mut sensor = Box::new(Sensor {
        detector: Detector::new(threshold(3)),
        sequence: Sequence::default(),
        knock: Knock::default(),
        settings: PathBuf::from(settings),
        modified: None,
        checked: f64::NEG_INFINITY,
        start: Instant::now(),
        clients,
        app: app.clone(),
    });
    sensor.reload();
    unsafe {
        // The SPU's drivers woken: the readings sent, every millisecond.
        for driver in services("AppleSPUHIDDriver") {
            for (key, value) in [("SensorPropertyReportingState", 1i32), ("SensorPropertyPowerState", 1), ("ReportInterval", 1000)] {
                let (key, value) = (cf_string(key), ffi::CFNumberCreate(ffi::kCFAllocatorDefault, ffi::SINT32, (&raw const value).cast()));
                ffi::IORegistryEntrySetCFProperty(driver, key, value);
                ffi::CFRelease(key);
                ffi::CFRelease(value);
            }
            ffi::IOObjectRelease(driver);
        }
        let device = ffi::IOHIDDeviceCreate(ffi::kCFAllocatorDefault, service);
        if device.is_null() || ffi::IOHIDDeviceOpen(device, 0) != 0 {
            eprintln!("ronnie knock-sensor: the accelerometer can't be opened");
            std::process::exit(1);
        }
        let buffer: &'static mut [u8] = Box::leak(vec![0u8; 4096].into_boxed_slice());
        ffi::IOHIDDeviceRegisterInputReportCallback(device, buffer.as_mut_ptr(), buffer.len() as isize, on_report, Box::into_raw(sensor).cast());
        ffi::IOHIDDeviceScheduleWithRunLoop(device, ffi::CFRunLoopGetCurrent(), ffi::kCFRunLoopDefaultMode);
        loop {
            ffi::CFRunLoopRunInMode(ffi::kCFRunLoopDefaultMode, 1.0, false);
        }
    }
}

// ——— Ronnie's side ———

/// Where Ronnie writes the user's sequence and settings for the service.
fn settings_path() -> Option<PathBuf> {
    crate::config::config_dir().map(|d| d.join("knock.json"))
}

/// The settings written for the service when they change.
pub fn write_settings(knock: &Knock) {
    static DONE: Mutex<Option<Knock>> = Mutex::new(None);
    let Ok(mut done) = DONE.lock() else { return };
    if done.as_ref() == Some(knock) {
        return;
    }
    *done = Some(knock.clone());
    if let (Some(path), Ok(json)) = (settings_path(), serde_json::to_vec_pretty(knock)) {
        let _ = std::fs::write(path, json);
    }
}

/// Whether the service is installed.
pub fn installed() -> bool {
    Path::new(PLIST).exists() && Path::new(HELPER).exists()
}

/// Ronnie's app (what is opened to bring it forward): the bundle this program is in.
fn app_path() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map_or_else(|| "Ronnie".to_owned(), |p| p.to_string_lossy().into_owned())
}

/// `s` quoted for the shell.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// A shell script run as root, macOS asking for the administrator's password (`prompt` said).
fn as_admin(script: &str, prompt: &str) -> Result<(), String> {
    let escape = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let apple = format!("do shell script \"{}\" with prompt \"{}\" with administrator privileges", escape(script), escape(prompt));
    let out = std::process::Command::new("/usr/bin/osascript").args(["-e", &apple]).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    // -128: the user cancelled.
    Err(if err.contains("-128") { "cancelled".to_owned() } else { err })
}

fn plist(settings: &Path, app: &str) -> String {
    let xml = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{HELPER}</string>
        <string>knock-sensor</string>
        <string>{}</string>
        <string>{}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <dict>
        <key>SuccessfulExit</key>
        <false/>
    </dict>
    <key>ThrottleInterval</key>
    <integer>10</integer>
    <key>ProcessType</key>
    <string>Interactive</string>
    <key>StandardErrorPath</key>
    <string>/Library/Logs/ronnie-knock.log</string>
</dict>
</plist>
"#,
        xml(&settings.to_string_lossy()),
        xml(app)
    )
}

/// The service installed (a copy of this program kept by root, its launchd declaration), started.
fn install(prompt: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let settings = settings_path().ok_or("no config folder")?;
    let declaration = std::env::temp_dir().join("ronnie-knock.plist");
    std::fs::write(&declaration, plist(&settings, &app_path())).map_err(|e| e.to_string())?;
    let (exe, declaration) = (quote(&exe.to_string_lossy()), quote(&declaration.to_string_lossy()));
    let script = format!(
        "mkdir -p /Library/PrivilegedHelperTools && cp -f {exe} {HELPER} && chown root:wheel {HELPER} && chmod 755 {HELPER} \
         && cp -f {declaration} {PLIST} && chown root:wheel {PLIST} && chmod 644 {PLIST} \
         && (launchctl bootout system/{LABEL} 2>/dev/null; true) && launchctl bootstrap system {PLIST}"
    );
    as_admin(&script, prompt)
}

fn uninstall(prompt: &str) -> Result<(), String> {
    as_admin(&format!("launchctl bootout system/{LABEL} 2>/dev/null; rm -f {PLIST} {HELPER} {SOCKET}"), prompt)
}

static BUSY: Mutex<bool> = Mutex::new(false);
static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// While the password is asked.
pub fn busy() -> bool {
    *BUSY.lock().unwrap_or_else(|p| p.into_inner())
}

/// Why the last install or uninstall failed ("cancelled": the user said no).
pub fn last_error() -> Option<String> {
    LAST_ERROR.lock().ok().and_then(|e| e.clone())
}

/// The service installed (`on`) or taken away, aside (macOS asks for the password); `done` called after.
pub fn set_installed(on: bool, prompt: String, done: impl FnOnce() + Send + 'static) {
    {
        let mut busy = BUSY.lock().unwrap_or_else(|p| p.into_inner());
        if *busy {
            return;
        }
        *busy = true;
    }
    std::thread::spawn(move || {
        let result = if on { install(&prompt) } else { uninstall(&prompt) };
        if let Err(e) = &result {
            crate::log::error(&format!("knock service: {e}"));
        }
        *LAST_ERROR.lock().unwrap_or_else(|p| p.into_inner()) = result.err();
        *BUSY.lock().unwrap_or_else(|p| p.into_inner()) = false;
        done();
    });
}

/// What recording a sequence asks of the user.
#[derive(Clone, PartialEq, Debug)]
pub enum Step {
    /// Tap the sequence.
    First,
    /// Once more, to be sure of it.
    Again,
    /// The second didn't match the first: from the start.
    Mismatch,
    /// Recorded (the gaps, in milliseconds).
    Done(Vec<u32>),
}

/// A sequence being recorded: the taps the service sends, twice, alike.
pub struct Recording {
    taps: Arc<Mutex<Vec<Instant>>>,
    stream: UnixStream,
    first: Option<Vec<u32>>,
    tolerance: f64,
    pub step: Step,
}

impl Recording {
    pub fn start(tolerance: f64) -> Result<Self, String> {
        let stream = UnixStream::connect(SOCKET).map_err(|e| e.to_string())?;
        let reader = stream.try_clone().map_err(|e| e.to_string())?;
        let taps: Arc<Mutex<Vec<Instant>>> = Arc::default();
        let sink = taps.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(reader).lines() {
                let Ok(line) = line else { break };
                if line.trim().parse::<u64>().is_ok() {
                    sink.lock().unwrap_or_else(|p| p.into_inner()).push(Instant::now());
                }
            }
        });
        Ok(Self { taps, stream, first: None, tolerance, step: Step::First })
    }

    /// The taps of the sequence being played.
    pub fn count(&self) -> usize {
        self.taps.lock().unwrap_or_else(|p| p.into_inner()).len()
    }

    /// Called often: a sequence played to its end taken (the next step).
    pub fn tick(&mut self) {
        let gaps = {
            let mut taps = self.taps.lock().unwrap_or_else(|p| p.into_inner());
            let Some(last) = taps.last() else { return };
            if last.elapsed() < RECORD_END {
                return;
            }
            let gaps: Vec<u32> = taps.windows(2).map(|w| (w[1] - w[0]).as_millis() as u32).collect();
            taps.clear();
            gaps
        };
        // One tap only: not a sequence.
        if gaps.is_empty() {
            return;
        }
        match self.first.take() {
            None => {
                self.first = Some(gaps);
                self.step = Step::Again;
            }
            Some(first) if matches(&first, &gaps, self.tolerance) => {
                self.step = Step::Done(first.iter().zip(&gaps).map(|(a, b)| (a + b) / 2).collect());
            }
            Some(_) => self.step = Step::Mismatch,
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sequence_matches_played_a_little_differently() {
        // Knock, knock-knock, (pause) knock.
        let recorded = [300, 150, 600];
        assert!(matches(&recorded, &[300, 150, 600], tolerance(1)));
        // A little faster, a little uneven.
        assert!(matches(&recorded, &[260, 140, 520], tolerance(1)));
        assert!(matches(&recorded, &[330, 120, 640], tolerance(1)));
        // Another rhythm, or another count.
        assert!(!matches(&recorded, &[150, 300, 600], tolerance(1)));
        assert!(!matches(&recorded, &[300, 150], tolerance(1)));
        assert!(!matches(&recorded, &[300, 150, 600, 200], tolerance(1)));
        // Twice as slow.
        assert!(!matches(&recorded, &[600, 300, 1200], tolerance(1)));
        // Loose lets more through than strict.
        assert!(matches(&recorded, &[300, 240, 600], tolerance(2)));
        assert!(!matches(&recorded, &[300, 240, 600], tolerance(0)));
    }

    #[test]
    fn taps_are_found_in_the_readings() {
        let mut d = Detector::new(threshold(3));
        let mut taps = Vec::new();
        // At rest, gravity on z, a little noise; two taps 300 ms apart, each ringing for 30 ms.
        for i in 0..3000 {
            let t = i as f64 / 1000.0;
            let noise = ((i * 7919) % 13) as f64 / 13.0 * 0.01;
            let ring = |at: f64| if t >= at && t < at + 0.03 { 0.4 * (1.0 - (t - at) / 0.03) * if i % 2 == 0 { 1.0 } else { -1.0 } } else { 0.0 };
            let z = -1.0 + noise + ring(1.0) + ring(1.3);
            if d.sample(t, [0.0, noise, z]) {
                taps.push(t);
            }
        }
        assert_eq!(taps.len(), 2, "{taps:?}");
        assert!((taps[1] - taps[0] - 0.3).abs() < 0.01);
    }

    #[test]
    fn a_sequence_ends_after_a_silence() {
        let mut s = Sequence::default();
        for t in [1.0, 1.3, 1.45] {
            s.push(t);
        }
        assert_eq!(s.ended(1.6, 0.9), None);
        assert_eq!(s.ended(2.5, 0.9), Some(vec![300, 150]));
        // A lone tap is no sequence.
        s.push(5.0);
        assert_eq!(s.ended(7.0, 0.9), None);
        assert_eq!(s.ended(8.0, 0.9), None);
    }

    #[test]
    fn the_service_declaration_names_the_settings() {
        let p = plist(Path::new("/Users/x/Library/Application Support/ronnie/knock.json"), "/Applications/Ronnie.app");
        assert!(p.contains("<string>/Users/x/Library/Application Support/ronnie/knock.json</string>"));
        assert!(p.contains("<string>knock-sensor</string>"));
        assert_eq!(quote("it's"), "'it'\\''s'");
    }
}
