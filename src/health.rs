//! Health of the SSH servers open in a tab: one quiet ssh per server runs a small sh loop that prints
//! its processor, memory, disks and uptime every few seconds (read from /proc on Linux; other
//! systems tell what they can).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::ssh::SshHost;

/// Seconds between two readings on the server.
const EVERY: u64 = 5;
/// After a dropped connection, the next try.
const RETRY: Duration = Duration::from_secs(30);
/// Starts each line of the loop's output (anything else, like a login message, is skipped).
const TAG: &str = "RONNIE_HEALTH";
impl OsInfo {
    /// "MariaDB 10.11.6", "MySQL 8.0.36": its MySQL server, if one listens.
    pub fn mysql_label(&self) -> Option<String> {
        if !self.db_ports.contains(&3306) {
            return None;
        }
        let words: Vec<&str> = self.db_version.split_whitespace().collect();
        // "Distrib 10.5.23-MariaDB" (the client), else "Ver 10.11.6-MariaDB" (the server).
        let at = words.iter().position(|w| *w == "Distrib").or_else(|| words.iter().position(|w| *w == "Ver"));
        let version = at.and_then(|i| words.get(i + 1)).copied().unwrap_or("");
        let maria = self.db_version.contains("MariaDB");
        let number: String = version.split('-').next().unwrap_or("").trim_end_matches(',').to_owned();
        let name = if maria { "MariaDB" } else { "MySQL" };
        Some(if number.is_empty() { name.to_owned() } else { format!("{name} {number}") })
    }
}

/// Readings kept for the curves (five minutes).
const HISTORY: usize = 60;
/// Starts the line telling the system and its updates waiting.
const OS_TAG: &str = "RONNIE_OS";
/// Readings between two looks at the updates (an hour).
const OS_EVERY: u64 = 3600 / EVERY;

/// The loop run on the server. Each line: tag | first line of /proc/stat | total and available memory
/// (kB) | total and used kB, then mount point, of the fullest disk | uptime (s) | 1-minute load | cores
/// | every disk the same way, separated by ";" (each device once).
/// Then, at the start and every hour, in a subshell (os-release's names kept in it): the OS tag | name
/// | version | its long version | id | packages to update | of them security fixes | restart asked
/// (1) | when the package lists were last read | the server's time | … | the certificates its web
/// server (nginx, Apache) uses, and Let's Encrypt's: "name,expiry (Unix time);" each. Counted without root and without
/// touching anything: apt simulates, dnf and yum read their cache, apk its index, pacman `checkupdates`.
fn script() -> String {
    format!(
        r#"i=0
while :; do
c=$(head -n 1 /proc/stat 2>/dev/null)
m=$(awk '/^MemTotal:/{{t=$2}} /^MemAvailable:/{{a=$2}} END{{if (t) print t, a}}' /proc/meminfo 2>/dev/null)
d=$(df -Pk 2>/dev/null | awk 'NR>1 && $1 ~ /^\/dev\// && $1 !~ /loop/ && $2>0 {{p=$3/$2; if (p>=b) {{b=p; r=$2" "$3" "$6}}}} END{{print r}}')
[ -n "$d" ] || d=$(df -Pk / 2>/dev/null | awk 'NR==2{{print $2" "$3" "$6}}')
u=$(cut -d ' ' -f 1 /proc/uptime 2>/dev/null)
l=$(cut -d ' ' -f 1 /proc/loadavg 2>/dev/null || sysctl -n vm.loadavg 2>/dev/null | awk '{{print $2}}')
n=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null)
a=$(df -Pk 2>/dev/null | awk 'NR>1 && $1 ~ /^\/dev\// && $1 !~ /loop/ && $2>0 && !s[$1]++ {{m=$6; for (i=7; i<=NF; i++) m=m" "$i; printf "%s%s %s %s", (k++ ? ";" : ""), $2, $3, m}}')
echo "{TAG}|$c|$m|$d|$u|$l|$n|$a" || exit
if [ $((i % {OS_EVERY})) -eq 0 ]; then (
n= v= w= o= p= s= r=0 a=
if [ -r /etc/os-release ]; then . /etc/os-release; n=$NAME; v=$VERSION_ID; w=$VERSION; o=$ID; fi
[ -n "$n" ] || n=$(uname -s) v=$(uname -r)
[ "$o" = debian ] && [ -r /etc/debian_version ] && v=$(cat /etc/debian_version)
if command -v apt-get >/dev/null 2>&1; then
x=$(LC_ALL=C apt-get -s -o Debug::NoLocking=1 dist-upgrade 2>/dev/null | grep '^Inst ')
if [ -n "$x" ]; then p=$(printf '%s\n' "$x" | wc -l); s=$(printf '%s\n' "$x" | grep -ci securi); else p=0 s=0; fi
a=$(stat -c %Y /var/lib/apt/lists 2>/dev/null)
elif command -v dnf >/dev/null 2>&1 || command -v yum >/dev/null 2>&1; then
k=dnf; command -v dnf >/dev/null 2>&1 || k=yum
x=$($k -C -q check-update 2>/dev/null); e=$?
[ $e -eq 0 ] && p=0
[ $e -eq 100 ] && p=$(printf '%s\n' "$x" | grep -cE '^[^[:space:]]+\.[^[:space:]]+[[:space:]]+[^[:space:]]+[[:space:]]+[^[:space:]]+$')
elif command -v apk >/dev/null 2>&1; then
p=$(apk version -l '<' 2>/dev/null | grep -c ' < ')
elif command -v checkupdates >/dev/null 2>&1; then
p=$(checkupdates 2>/dev/null | grep -c .)
fi
[ -f /var/run/reboot-required ] && r=1
h=$(hostname 2>/dev/null)
k=$(uname -r 2>/dev/null)
m=$(uname -m 2>/dev/null)
q=$(grep -m1 'model name' /proc/cpuinfo 2>/dev/null | cut -d: -f2 | sed 's/^ *//')
x=$(hostname -I 2>/dev/null | awk '{{print $1}}')
[ -n "$x" ] || x=$(ip -4 route get 1.1.1.1 2>/dev/null | awk '{{for (i=1; i<NF; i++) if ($i=="src") print $(i+1)}}')
f=$(systemctl --failed --no-legend --plain 2>/dev/null | grep -c .)
y=$(docker ps -q 2>/dev/null | grep -c .)
d=""
for e in $( (ss -ltnH 2>/dev/null || netstat -ltn 2>/dev/null) | awk '{{print $4}}' | sed 's/.*://' | sort -un); do
case $e in 3306|1433) d="$d$e,";; esac
done
u=$( (mariadbd --version || /usr/sbin/mariadbd --version || mysqld --version || /usr/sbin/mysqld --version || mariadb --version || mysql --version) 2>/dev/null | head -1 | tr '|' ' ')
z=$(docker ps --format '{{{{.Names}}}} ({{{{.Image}}}})' 2>/dev/null | head -30 | tr '|' ' ' | tr '\n' ';')
cl=""
for cf in $( (grep -RhoE '^[[:space:]]*(ssl_certificate|SSLCertificateFile)[[:space:]]+[^;[:space:]]+' /etc/nginx/nginx.conf /etc/nginx/conf.d /etc/nginx/sites-enabled /etc/apache2/sites-enabled /etc/httpd/conf /etc/httpd/conf.d | awk '{{print $NF}}'; ls /etc/letsencrypt/live/*/cert.pem) 2>/dev/null | tr -d '"' | grep -v -e snakeoil -e '\$' | sort -u | head -50); do
[ -r "$cf" ] || continue
ce=$(openssl x509 -noout -enddate -in "$cf" 2>/dev/null | cut -d= -f2)
[ -n "$ce" ] || continue
cs=$(date -d "$ce" +%s 2>/dev/null) || continue
cn=$(openssl x509 -noout -subject -nameopt RFC2253 -in "$cf" 2>/dev/null | sed -n 's/.*CN=\([^,]*\).*/\1/p' | tr '|;,' '   ')
cl="$cl${{cn:-$cf}},$cs;"
done
echo "{OS_TAG}|$n|$v|$w|$o|$p|$s|$r|$a|$(date +%s)|$h|$k|$m|$q|$x|$f|$y|$d|$u|$z|$cl"
) || exit; fi
i=$((i + 1))
sleep {EVERY}
done"#
    )
}

/// What the server last told.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Stats {
    /// Processor busy since the reading before (0 to 100), once two readings came.
    pub cpu: Option<f32>,
    pub load: Option<f32>,
    pub cores: Option<u32>,
    /// Memory used and total, in bytes (used: what isn't available).
    pub mem: Option<(u64, u64)>,
    /// The fullest disk: used and total bytes, mount point.
    pub disk: Option<(u64, u64, String)>,
    /// Every disk, as the server lists them: used and total bytes, mount point.
    pub disks: Vec<(u64, u64, String)>,
    pub uptime: Option<Duration>,
}

impl Stats {
    pub fn mem_percent(&self) -> Option<f32> {
        self.mem.filter(|(_, t)| *t > 0).map(|(u, t)| u as f32 * 100.0 / t as f32)
    }

    pub fn disk_percent(&self) -> Option<f32> {
        self.disk.as_ref().filter(|(_, t, _)| *t > 0).map(|(u, t, _)| *u as f32 * 100.0 / *t as f32)
    }
}

/// /proc/stat's "cpu" line: (busy, total) jiffies.
fn cpu_times(line: &str) -> Option<(u64, u64)> {
    let mut fields = line.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    // user nice system idle iowait irq softirq steal (guest is already counted in user).
    let v: Vec<u64> = fields.take(8).filter_map(|f| f.parse().ok()).collect();
    if v.len() < 4 {
        return None;
    }
    let total: u64 = v.iter().sum();
    let idle = v[3] + v.get(4).copied().unwrap_or(0);
    Some((total - idle, total))
}

/// One line of the loop, with the processor times of the reading before (to compare with).
fn parse(line: &str, before: Option<(u64, u64)>) -> Option<(Stats, Option<(u64, u64)>)> {
    let rest = line.trim_end().strip_prefix(TAG)?.strip_prefix('|')?;
    let f: Vec<&str> = rest.split('|').collect();
    if f.len() < 6 {
        return None;
    }
    let times = cpu_times(f[0]);
    let cpu = match (before, times) {
        (Some((b0, t0)), Some((b1, t1))) if t1 > t0 => Some(((b1.saturating_sub(b0)) as f32 * 100.0 / (t1 - t0) as f32).clamp(0.0, 100.0)),
        _ => None,
    };
    let nums = |s: &str| s.split_whitespace().map(|n| n.parse::<u64>().ok()).collect::<Vec<_>>();
    let mem = match nums(f[1])[..] {
        [Some(total), Some(available)] if total > 0 => Some((total.saturating_sub(available) * 1024, total * 1024)),
        _ => None,
    };
    let disk_of = |s: &str| {
        let mut parts = s.splitn(3, ' ');
        match (parts.next().and_then(|n| n.parse::<u64>().ok()), parts.next().and_then(|n| n.parse::<u64>().ok()), parts.next()) {
            (Some(total), Some(used), Some(mount)) if total > 0 => Some((used * 1024, total * 1024, mount.trim().to_owned())),
            _ => None,
        }
    };
    let disk = disk_of(f[2]);
    // Not told by a loop started before Ronnie asked for it.
    let disks = f.get(6).map_or_else(Vec::new, |a| a.split(';').filter_map(disk_of).collect());
    let uptime = f[3].trim().parse::<f64>().ok().map(Duration::from_secs_f64);
    let load = f[4].trim().replace(',', ".").parse().ok();
    let cores = f[5].trim().parse().ok().filter(|n| *n > 0);
    Some((Stats { cpu, load, cores, mem, disk, disks, uptime }, times))
}

/// The server's system, and the updates waiting.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct OsInfo {
    /// "Debian", "Ubuntu", "AlmaLinux"…
    pub name: String,
    /// "12.8", "22.04.4"…
    pub version: String,
    /// os-release's ID ("debian", "ubuntu", "fedora"…).
    pub id: String,
    /// Packages that can be updated (None: nothing on the server counts them).
    pub pending: Option<u32>,
    /// Of them, security fixes (apt only).
    pub security: Option<u32>,
    /// A restart asked for (Debian, Ubuntu).
    pub reboot: bool,
    /// The machine's name, kernel, architecture, processor, address on its network.
    pub hostname: String,
    pub kernel: String,
    pub arch: String,
    pub cpu_model: String,
    pub ip: String,
    /// systemd services failed (None: no systemd).
    pub failed: Option<u32>,
    /// Docker containers running (None: no docker, or not allowed).
    pub containers: Option<u32>,
    /// Database servers listening: 3306 (MySQL, MariaDB), 1433 (SQL Server).
    pub db_ports: Vec<u16>,
    /// What the MySQL / MariaDB server tells of its version ("mysqld  Ver 10.11.6-MariaDB…").
    pub db_version: String,
    /// The containers running: "name (image)".
    pub container_names: Vec<String>,
    /// How old the package lists are (apt).
    pub lists_age: Option<Duration>,
    /// The TLS certificates its web server uses (nginx, Apache): their name (CN), when they expire (Unix
    /// time); each name once (its latest), soonest first.
    pub certs: Vec<(String, i64)>,
}

impl OsInfo {
    /// The certificate expiring first.
    pub fn first_cert(&self) -> Option<&(String, i64)> {
        self.certs.iter().min_by_key(|c| c.1)
    }
}

impl OsInfo {
    /// "Debian 12.8".
    pub fn label(&self) -> String {
        format!("{} {}", self.name, self.version).trim().to_owned()
    }
}

/// The line telling the system.
fn parse_os(line: &str) -> Option<OsInfo> {
    let rest = line.trim_end().strip_prefix(OS_TAG)?.strip_prefix('|')?;
    let f: Vec<&str> = rest.split('|').map(str::trim).collect();
    if f.len() < 9 {
        return None;
    }
    let name = f[0].trim_end_matches(" GNU/Linux").trim_end_matches(" Linux").to_owned();
    let name = if name.is_empty() { f[0].to_owned() } else { name };
    // Ubuntu's VERSION_ID is "22.04", its VERSION "22.04.4 LTS (Jammy Jellyfish)": the point release.
    let long = f[2].split_whitespace().next().unwrap_or("");
    let version = if !f[1].is_empty() && long.starts_with(f[1]) && long.len() > f[1].len() { long.to_owned() } else { f[1].to_owned() };
    let number = |s: &str| s.parse::<u32>().ok();
    let lists_age = match (f[7].parse::<i64>(), f[8].parse::<i64>()) {
        (Ok(read), Ok(now)) if now >= read => Some(Duration::from_secs((now - read) as u64)),
        _ => None,
    };
    let field = |i: usize| f.get(i).map(|s| (*s).to_owned()).unwrap_or_default();
    let count = |i: usize| f.get(i).and_then(|s| s.parse::<u32>().ok());
    Some(OsInfo {
        name,
        version,
        id: f[3].to_owned(),
        pending: number(f[4]),
        security: number(f[5]),
        reboot: f[6] == "1",
        lists_age,
        hostname: field(9),
        kernel: field(10),
        arch: field(11),
        cpu_model: field(12).split_whitespace().collect::<Vec<_>>().join(" "),
        ip: field(13),
        // An error (no systemctl) counts nothing: 0 lines, as a system without failures.
        failed: count(14),
        containers: count(15).filter(|_| f.get(15).is_some()),
        db_ports: field(16).split(',').filter_map(|p| p.parse().ok()).collect(),
        db_version: field(17),
        container_names: field(18).split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect(),
        certs: certs(&field(19)),
    })
}

/// "name,expiry;…": each name once (the latest of its files, a renewed one beside an old copy), soonest first.
fn certs(field: &str) -> Vec<(String, i64)> {
    let mut latest: HashMap<String, i64> = HashMap::new();
    for (name, at) in field.split(';').filter_map(|c| c.rsplit_once(',')) {
        let (name, Ok(at)) = (name.trim(), at.trim().parse::<i64>()) else { continue };
        if name.is_empty() {
            continue;
        }
        let e = latest.entry(name.to_owned()).or_insert(at);
        *e = (*e).max(at);
    }
    let mut out: Vec<(String, i64)> = latest.into_iter().collect();
    out.sort_by_key(|c| (c.1, c.0.clone()));
    out
}

#[derive(Default)]
struct Shared {
    stats: Option<Stats>,
    /// The system, and when it was read.
    os: Option<(OsInfo, Instant)>,
    /// A new look at the system asked for, not answered yet.
    checking: bool,
    /// The last readings' processor and memory (percent), oldest first.
    history: std::collections::VecDeque<(Option<f32>, Option<f32>)>,
    /// When the last reading came.
    at: Option<Instant>,
    /// The server refused the login without asking anyone: not tried again (each try would count as a
    /// failed login).
    refused: bool,
    /// The last connection ended without reading anything: what ssh said (cleared by the next reading).
    failed: Option<String>,
}

/// One server watched in the background; dropped, its ssh stops.
pub struct Monitor {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    /// The connection started again at once (not after the usual wait): a new look asked for.
    again: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl Monitor {
    fn start(host: SshHost, askpass: crate::askpass::Server, ctx: crate::waker::Waker) -> Self {
        let monitor = Self { shared: Default::default(), stop: Default::default(), again: Default::default(), child: Default::default() };
        let (shared, stop, again, child) = (monitor.shared.clone(), monitor.stop.clone(), monitor.again.clone(), monitor.child.clone());
        let _ = std::thread::Builder::new().name("health".into()).spawn(move || run(&host, &askpass, &ctx, &shared, &stop, &again, &child));
        monitor
    }

    /// The last reading, and how old it is.
    pub fn stats(&self) -> Option<(Stats, Duration)> {
        let shared = self.shared.lock().unwrap();
        Some((shared.stats.clone()?, shared.at?.elapsed()))
    }

    /// The server's system and its updates, and how long ago they were read.
    pub fn os(&self) -> Option<(OsInfo, Duration)> {
        let shared = self.shared.lock().unwrap();
        shared.os.as_ref().map(|(os, at)| (os.clone(), at.elapsed()))
    }

    /// The last readings' processor and memory (percent), oldest first.
    pub fn history(&self) -> Vec<(Option<f32>, Option<f32>)> {
        self.shared.lock().unwrap().history.iter().copied().collect()
    }

    /// The last try ended without a reading: ssh's last words.
    pub fn failed(&self) -> Option<String> {
        self.shared.lock().unwrap().failed.clone()
    }

    /// The login was refused (not tried again).
    pub fn refused(&self) -> bool {
        self.shared.lock().unwrap().refused
    }

    /// A new look asked for, not answered yet.
    pub fn checking(&self) -> bool {
        self.shared.lock().unwrap().checking
    }

    /// The system and its updates read again now: the loop on the server started again (it reads
    /// them first).
    pub fn refresh(&self) {
        self.shared.lock().unwrap().checking = true;
        self.again.store(true, Ordering::SeqCst);
        if let Some(child) = self.child.lock().unwrap().as_mut() {
            let _ = child.kill();
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(child) = self.child.lock().unwrap().as_mut() {
            let _ = child.kill();
        }
    }
}

/// The ssh running the loop: the host's options, no terminal, and nothing asked to anyone (the saved
/// password, if the host uses one, is all it gets; an unknown host key fails instead of asking).
fn command(host: &SshHost) -> crate::ssh::Launch {
    let mut launch = host.exec_command(&format!("sh -c {}", crate::ssh::sh_quote(&script())));
    // It ends with "-T", "--", host, the command.
    let at = launch.args.len().saturating_sub(4);
    let options = ["StrictHostKeyChecking=yes", "NumberOfPasswordPrompts=1", "LogLevel=ERROR"];
    for (i, option) in options.iter().enumerate() {
        launch.args.splice(at + 2 * i..at + 2 * i, ["-o".to_owned(), (*option).to_owned()]);
    }
    launch
}

fn run(host: &SshHost, askpass: &crate::askpass::Server, ctx: &crate::waker::Waker, shared: &Mutex<Shared>, stop: &AtomicBool, again: &AtomicBool, slot: &Mutex<Option<Child>>) {
    let launch = command(host);
    while !stop.load(Ordering::SeqCst) {
        let mut cmd = Command::new(&launch.program);
        cmd.args(&launch.args).envs(launch.env.iter().cloned()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let Ok(mut child) = cmd.spawn() else { return };
        // Not interactive: only the saved password, never a question in the window.
        askpass.allow(child.id(), host);
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        *slot.lock().unwrap() = Some(child);
        // Dropped while starting: the kill missed it.
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let errors = std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(stderr) = stderr {
                let _ = stderr.take(16 * 1024).read_to_string(&mut text);
            }
            text
        });
        let mut before = None;
        for line in stdout.into_iter().flat_map(|s| BufReader::new(s).lines()).map_while(Result::ok) {
            if let Some(os) = parse_os(&line) {
                let mut shared = shared.lock().unwrap();
                shared.os = Some((os, Instant::now()));
                shared.checking = false;
                drop(shared);
                ctx.request_repaint();
            } else if let Some((stats, times)) = parse(&line, before) {
                before = times;
                let mut shared = shared.lock().unwrap();
                shared.history.push_back((stats.cpu, stats.mem_percent()));
                while shared.history.len() > HISTORY {
                    shared.history.pop_front();
                }
                shared.stats = Some(stats);
                shared.at = Some(Instant::now());
                shared.failed = None;
                drop(shared);
                ctx.request_repaint();
            }
        }
        if let Some(mut child) = slot.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let said = errors.join().unwrap_or_default();
        let errors = said.to_lowercase();
        // Stopped to look again: started again at once.
        if again.swap(false, Ordering::SeqCst) {
            continue;
        }
        if errors.contains("permission denied") || errors.contains("too many authentication failures") {
            shared.lock().unwrap().refused = true;
            crate::log::info(&format!("health {}: login refused", host.name));
            return;
        }
        // Dropped network, server restarting, host key not trusted yet: told, then tried again later.
        let last = said.lines().map(str::trim).filter(|l| !l.is_empty()).last().unwrap_or("no answer").to_owned();
        shared.lock().unwrap().failed = Some(last);
        ctx.request_repaint();
        let until = Instant::now() + RETRY;
        // A new look asked for meanwhile: now.
        while Instant::now() < until && !stop.load(Ordering::SeqCst) && !again.swap(false, Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

fn same_login(a: &SshHost, b: &SshHost) -> bool {
    (&a.host, a.port, &a.user, a.auth, &a.identity_file, &a.jump, &a.options, a.password_saved) == (&b.host, b.port, &b.user, b.auth, &b.identity_file, &b.jump, &b.options, b.password_saved)
}

/// The servers watched, by host.
#[derive(Default)]
pub struct Monitors {
    watched: HashMap<Uuid, (SshHost, Monitor)>,
    /// When each host's ssh panes were first seen connected: watched only after a few seconds, once
    /// their own login (and any question it asks) is through.
    seen: HashMap<Uuid, Instant>,
}

impl Monitors {
    /// Watches exactly the hosts in `open` (hosts with a live SSH pane).
    pub fn keep(&mut self, open: &[&SshHost], askpass: &crate::askpass::Server, ctx: &crate::waker::Waker) {
        self.seen.retain(|id, _| open.iter().any(|h| h.id == *id));
        // A host whose login changed starts over with the new one (not for the file manager's folders
        // or its saved commands).
        self.watched.retain(|id, (host, _)| open.iter().any(|h| h.id == *id && same_login(h, host)));
        for host in open {
            // A login it can't do without asking: nothing to show.
            if matches!(host.auth_method(), crate::ssh::SshAuth::Ask | crate::ssh::SshAuth::Interactive) || self.watched.contains_key(&host.id) {
                continue;
            }
            let since = *self.seen.entry(host.id).or_insert_with(Instant::now);
            if since.elapsed() >= Duration::from_secs(4) {
                self.watched.insert(host.id, ((*host).clone(), Monitor::start((*host).clone(), askpass.clone(), ctx.clone())));
            } else {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
    }

    /// Forgets the hosts whose login was refused, so that a reconnection tries again.
    pub fn retry(&mut self, host: Uuid) {
        if self.watched.get(&host).is_some_and(|(_, m)| m.shared.lock().unwrap().refused) {
            self.watched.remove(&host);
            self.seen.remove(&host);
        }
    }

    pub fn get(&self, host: Uuid) -> Option<&Monitor> {
        self.watched.get(&host).map(|(_, m)| m)
    }

    pub fn clear(&mut self) {
        self.watched.clear();
        self.seen.clear();
    }

    pub fn iter(&self) -> impl Iterator<Item = (&SshHost, &Monitor)> {
        self.watched.values().map(|(h, m)| (h, m))
    }
}

/// "3,4 Go", "512 Mo"...
pub fn bytes(n: u64, units: [&str; 4]) -> String {
    let n = n as f64;
    let (value, unit) = if n >= 1e12 { (n / 1e12, units[3]) } else if n >= 1e9 { (n / 1e9, units[2]) } else if n >= 1e6 { (n / 1e6, units[1]) } else { (n / 1e3, units[0]) };
    if value >= 100.0 { format!("{value:.0} {unit}") } else { format!("{value:.1} {unit}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_linux_line() {
        let first = format!("{TAG}|cpu  100 0 100 800 0 0 0 0 0 0|8000000 2000000|61000000 30500000 /|12345.67|0.52|4");
        let (stats, times) = parse(&first, None).unwrap();
        assert_eq!(stats.cpu, None);
        assert_eq!(stats.mem, Some((6000000 * 1024, 8000000 * 1024)));
        assert_eq!(stats.disk, Some((30500000 * 1024, 61000000 * 1024, "/".to_owned())));
        assert_eq!(stats.disk_percent().map(f32::round), Some(50.0));
        assert_eq!(stats.uptime.map(|d| d.as_secs()), Some(12345));
        assert_eq!((stats.load, stats.cores), (Some(0.52), Some(4)));
        // 100 more busy jiffies out of 400: 25 %.
        let second = format!("{TAG}|cpu  150 0 150 1100 0 0 0 0 0 0|8000000 2000000|61000000 30500000 /data disk|12350|0.5|4");
        let (stats, _) = parse(&second, times).unwrap();
        assert_eq!(stats.cpu, Some(25.0));
        assert_eq!(stats.disk.unwrap().2, "/data disk");
        assert!(stats.disks.is_empty());
        let third = format!("{TAG}|cpu  150 0 150 1100 0 0 0 0 0 0|8000000 2000000|61000000 30500000 /|12350|0.5|4|61000000 30500000 /;20000000 1000000 /mnt/my backups");
        let (stats, _) = parse(&third, None).unwrap();
        assert_eq!(stats.disks, vec![(30500000 * 1024, 61000000 * 1024, "/".to_owned()), (1000000 * 1024, 20000000 * 1024, "/mnt/my backups".to_owned())]);
    }

    #[test]
    fn reads_the_system() {
        let os = parse_os(&format!("{OS_TAG}|Debian GNU/Linux|12.8|12 (bookworm)|debian|14|3|1|1733700000|1733750000")).unwrap();
        assert_eq!(os.label(), "Debian 12.8");
        assert_eq!((os.pending, os.security, os.reboot), (Some(14), Some(3), true));
        assert_eq!(os.lists_age, Some(Duration::from_secs(50000)));
        let os = parse_os(&format!("{OS_TAG}|Ubuntu|22.04|22.04.4 LTS (Jammy Jellyfish)|ubuntu|0|0|0||1733750000")).unwrap();
        assert_eq!((os.label().as_str(), os.pending, os.reboot, os.lists_age), ("Ubuntu 22.04.4", Some(0), false, None));
        let os = parse_os(&format!("{OS_TAG}|AlmaLinux|9.5|9.5 (Teal Serval)|almalinux|||0||1")).unwrap();
        assert_eq!((os.label().as_str(), os.pending), ("AlmaLinux 9.5", None));
        assert!(parse(&format!("{OS_TAG}|Debian|12|12|debian|0|0|0||1"), None).is_none());
        let os = parse_os(&format!("{OS_TAG}|Debian GNU/Linux|12|12 (bookworm)|debian|0|0|0||1|web1|6.1.0|x86_64|Intel Xeon|10.0.0.5|0|2|3306,|/usr/sbin/mariadbd  Ver 10.11.6-MariaDB-0+deb12u1 for debian-linux-gnu on x86_64")).unwrap();
        assert_eq!((os.mysql_label().as_deref(), os.containers, os.ip.as_str()), (Some("MariaDB 10.11.6"), Some(2), "10.0.0.5"));
        let os = parse_os(&format!("{OS_TAG}|Ubuntu|22.04|22.04|ubuntu|0|0|0||1|db|5.15|x86_64||||0|3306,|mysqld  Ver 8.0.36-0ubuntu0.22.04.1 for Linux on x86_64 ((Ubuntu))")).unwrap();
        assert_eq!(os.mysql_label().as_deref(), Some("MySQL 8.0.36"));
    }

    #[test]
    fn reads_the_certificates() {
        let os = parse_os(&format!("{OS_TAG}|Debian|12|12|debian|0|0|0||1|web|6.1|x86_64||||0||||b.fr,2000;a.fr,1000;b.fr,3000;,5;bad;c.fr,x")).unwrap();
        assert_eq!(os.certs, vec![("a.fr".to_owned(), 1000), ("b.fr".to_owned(), 3000)]);
        assert_eq!(os.first_cert(), Some(&("a.fr".to_owned(), 1000)));
        // Before the certificates were read: none.
        let os = parse_os(&format!("{OS_TAG}|Debian|12|12|debian|0|0|0||1")).unwrap();
        assert!(os.certs.is_empty());
    }

    #[test]
    fn reads_what_another_system_tells() {
        let (stats, _) = parse(&format!("{TAG}|||250000000 100000000 /System/Volumes/Data||1,85|8"), None).unwrap();
        assert_eq!((stats.cpu, stats.mem, stats.uptime), (None, None, None));
        assert_eq!((stats.load, stats.cores), (Some(1.85), Some(8)));
        assert!(stats.disk.is_some());
        assert!(parse("Welcome to the server", None).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn script_runs_here() {
        // The command as ssh hands it to the server's shell, on this computer (Linux or macOS): two
        // readings, the second with the processor.
        let mut child = Command::new("sh").arg("-c").arg(format!("sh -c {}", crate::ssh::sh_quote(&script()))).stdout(Stdio::piped()).spawn().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let first = lines.next().unwrap().unwrap();
        let (stats, times) = parse(&first, None).unwrap();
        // The system, after the first reading.
        let os = parse_os(&lines.next().unwrap().unwrap()).unwrap();
        assert!(!os.name.is_empty());
        assert!(stats.disk.is_some() && !stats.disks.is_empty() && stats.cores.is_some() && stats.load.is_some(), "{first}");
        if cfg!(target_os = "linux") {
            let (stats, _) = parse(&lines.next().unwrap().unwrap(), times).unwrap();
            assert!(stats.cpu.is_some() && stats.mem.is_some() && stats.uptime.is_some());
        }
        let _ = child.kill();
    }
}
