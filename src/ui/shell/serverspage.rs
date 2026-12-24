//! The SSH section's home: every saved server at a glance — online or not, its system and whether it is
//! up to date and still supported, its processor, memory and disks (a curve of the last minutes), how
//! long it has been up, its failed services — with a click to connect, look again or edit it.
//!
//! The page opens no connection by itself: it shows what was last read of each server (kept on disk,
//! in servers-seen.json), live for those with an open pane. « Check » (or « Check all ») connects once,
//! quietly (see crate::health), until the system and two readings came, then lets go.

use std::time::Duration;

use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, Hsla, SharedString, Window, div, prelude::*, px,
    rgb,
};
use uuid::Uuid;

use super::rack::Row;
use super::trackpage::{line, text};
use super::{Page, Shell, with_alpha_hsla};
use crate::health::{OsInfo, Stats};
use crate::ssh::{SshAuth, SshHost};
use crate::ui::colors::{self, Glass, hex, hsla, stone};
use crate::ui::icons::icon;

const CARD_W: f32 = 372.0;
/// Days left under which a certificate is shown (Let's Encrypt renews at 30: at 21, renewing failed).
const CERT_WARN: i64 = 21;

/// Days before the first of its certificates expires (negative: expired).
fn cert_days(o: &OsInfo) -> Option<i64> {
    let (_, at) = o.first_cert()?;
    Some((*at - chrono::Utc::now().timestamp()).div_euclid(86_400))
}

/// A certificate's expiry, as a day.
fn cert_day(at: i64, fr: bool) -> String {
    chrono::DateTime::from_timestamp(at, 0).map(|d| d.with_timezone(&chrono::Local).format(if fr { "%d/%m/%Y" } else { "%Y-%m-%d" }).to_string()).unwrap_or_default()
}

/// Which servers show.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum Filter {
    #[default]
    All,
    /// Something to do: updates, a restart, a system no longer supported, a failed service, a disk full.
    Attention,
    Offline,
    /// Never checked (nothing known of them).
    Never,
    /// The figures' filters: reachable, updates waiting, security fixes, no longer supported, restart.
    Reachable,
    Updates,
    Security,
    Unsupported,
    Reboots,
}

/// What was last read of a server.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct Seen {
    stats: Stats,
    os: Option<OsInfo>,
    /// When (seconds since 1970).
    at: i64,
}

/// The servers last read, by id: loaded once, written when a check ends.
static SEEN: std::sync::Mutex<Option<std::collections::HashMap<Uuid, Seen>>> = std::sync::Mutex::new(None);

fn seen_path() -> Option<std::path::PathBuf> {
    Some(crate::config::config_dir()?.join("servers-seen.json"))
}

fn with_seen<R>(f: impl FnOnce(&mut std::collections::HashMap<Uuid, Seen>) -> R) -> R {
    let mut seen = SEEN.lock().unwrap();
    let map = seen.get_or_insert_with(|| seen_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
    f(map)
}

fn save_seen() {
    let Some(path) = seen_path() else { return };
    let Ok(json) = with_seen(|m| serde_json::to_string(m)) else { return };
    if let Err(e) = crate::claude::write_atomic(&path, &json) {
        crate::log::error(&format!("{}: {e}", path.display()));
    }
}

/// "à l'instant", "il y a 5 min", "il y a 3 h", "il y a 2 j".
fn ago(secs: i64, t: &crate::i18n::Strings) -> String {
    match secs {
        s if s < 60 => t.srv_seen_now.to_owned(),
        s if s < 3600 => t.srv_seen_ago.replace("{n}", &format!("{} min", s / 60)),
        s if s < 86_400 => t.srv_seen_ago.replace("{n}", &format!("{} h", s / 3600)),
        s => t.srv_seen_ago.replace("{n}", &format!("{} {}", s / 86_400, t.srv_days)),
    }
}

/// Where a server stands, as its card shows it.
enum Live {
    /// Its reading (live, or the last one kept: how many seconds ago); its system, if read; the
    /// processor's last readings; a check under way.
    On(
        Box<Stats>,
        Option<OsInfo>,
        Vec<(Option<f32>, Option<f32>)>,
        bool,
        Option<i64>,
    ),
    /// Never read: « Check » to.
    Never,
    Connecting,
    /// Not heard from for a while, or never reached.
    Offline,
    Refused,
    /// Its login asks something at each connection: not watched.
    Asks,
}

/// The distribution's color and its two letters.
fn distro(id: &str, name: &str) -> (Hsla, String) {
    let color = match id {
        "debian" | "raspbian" => 0xd70a53,
        "ubuntu" => 0xe95420,
        "almalinux" => 0x0f4266,
        "rocky" => 0x10b981,
        "centos" => 0x932279,
        "fedora" => 0x51a2da,
        "rhel" => 0xee0000,
        "alpine" => 0x0d597f,
        "arch" => 0x1793d1,
        "opensuse-leap" | "opensuse-tumbleweed" => 0x73ba25,
        "linuxmint" => 0x87cf3e,
        _ => 0x7c8799,
    };
    let letters: String = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .take(2)
        .collect();
    (
        rgb(color).into(),
        if letters.is_empty() {
            "?".into()
        } else {
            letters
        },
    )
}

/// The distribution's logo (Simple Icons), Tux for the others.
fn logo(id: &str) -> &'static str {
    match id {
        "debian" => "os-debian",
        "ubuntu" => "os-ubuntu",
        "almalinux" => "os-almalinux",
        "rocky" => "os-rockylinux",
        "centos" => "os-centos",
        "fedora" => "os-fedora",
        "rhel" => "os-redhat",
        "alpine" => "os-alpinelinux",
        "arch" => "os-archlinux",
        "opensuse-leap" | "opensuse-tumbleweed" => "os-opensuse",
        "linuxmint" => "os-linuxmint",
        "raspbian" => "os-raspberrypi",
        _ => "os-linux",
    }
}

/// "bob@example.com:2222".
fn address(h: &SshHost) -> String {
    let user = h
        .user
        .as_deref()
        .map(|u| format!("{u}@"))
        .unwrap_or_default();
    let port = h
        .port
        .filter(|p| *p != 22)
        .map(|p| format!(":{p}"))
        .unwrap_or_default();
    format!("{user}{}{port}", h.host)
}

/// "12 j 4 h", "3 h 20 min".
fn uptime(d: Duration, t: &crate::i18n::Strings) -> String {
    let (days, h, m) = (
        d.as_secs() / 86_400,
        d.as_secs() / 3600 % 24,
        d.as_secs() / 60 % 60,
    );
    if days > 0 {
        t.health_days
            .replace("{d}", &days.to_string())
            .replace("{h}", &h.to_string())
    } else {
        t.health_hours
            .replace("{h}", &h.to_string())
            .replace("{m}", &m.to_string())
    }
}

/// Green, then yellow from 80 %, red from 90 %.
fn level(g: &Glass, yellow: Hsla, p: f32) -> Hsla {
    if p >= 90.0 {
        colors::danger()
    } else if p >= 80.0 {
        yellow
    } else {
        g.accent
    }
}

/// A gauge: its name, a bar, the value.
fn gauge(g: &Glass, yellow: Hsla, label: &str, percent: Option<f32>, detail: String) -> AnyElement {
    let p = percent.unwrap_or(0.0).clamp(0.0, 100.0);
    let color = level(g, yellow, p);
    // Obsidienne: a row of lamps, the value in wide letters.
    if g.obsidian {
        const LAMPS: usize = 18;
        let lit = (p / 100. * LAMPS as f32).round() as usize;
        return div()
            .flex_1()
            .min_w(px(136.))
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(div().flex().items_baseline().justify_between().child(text(12.5, stone(0xc3bdd0), label.to_owned())).child(div().font_family(super::obsidian::WIDE).text_size(px(20.)).whitespace_nowrap().child(percent.map_or("—".into(), |p| format!("{p:.0} %")))))
            .child(div().flex().gap(px(3.)).h(px(13.)).children((0..LAMPS).map(|i| div().flex_1().h_full().bg(if i < lit { color } else { hex(0x000000, 0.55) }))))
            .child(line(11.5, stone(0xb3adc0), detail))
            .into_any_element();
    }
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(6.))
                .child(text(10.5, g.muted, label.to_uppercase()).font_weight(FontWeight::BOLD))
                .child(div().flex_1())
                .child(
                    text(
                        13.,
                        if percent.is_some() { g.text } else { g.muted },
                        percent.map_or("—".into(), |p| format!("{p:.0} %")),
                    )
                    .font_weight(FontWeight::BOLD),
                ),
        )
        .child(
            div().h(px(6.)).rounded(px(3.)).bg(g.hover).child(
                div()
                    .h_full()
                    .rounded(px(3.))
                    .bg(color)
                    .w(gpui::relative(p / 100.0)),
            ),
        )
        .child(line(10.5, g.muted, detail))
        .into_any_element()
}

/// The processor's last minutes, as thin bars.
fn curve(g: &Glass, history: &[(Option<f32>, Option<f32>)]) -> AnyElement {
    let bars = history.iter().map(|(cpu, _)| {
        let p = cpu.unwrap_or(0.0).clamp(0.0, 100.0);
        div()
            .flex_1()
            .h(px((p / 100.0 * 30.0).max(1.5)))
            .rounded_t(px(1.5))
            .bg(with_alpha_hsla(g.accent, 0.35 + 0.65 * p / 100.0))
    });
    div()
        .h(px(32.))
        .flex()
        .items_end()
        .gap(px(1.))
        .px(px(2.))
        .children(bars)
        .into_any_element()
}

impl Shell {
    /// The home shown.
    pub(super) fn open_servers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Some(Page::Notes) {
            cx.global_mut::<super::Shared>().notes.flush();
        }
        self.settings_page = None;
        self.page = Some(Page::Servers);
        // Its search field, made the first time.
        if self.servers_query.is_none() {
            let t = self.config.settings.language.strings();
            let field = cx.new(|cx| crate::ui::field::Field::new(format!("🔍  {}", t.srv_search), cx));
            let sub = cx.subscribe_in(&field, window, |_, field, ev: &crate::ui::field::FieldEvent, _, cx| {
                if matches!(ev, crate::ui::field::FieldEvent::Cancel) {
                    field.update(cx, |f, cx| f.set_text("", cx));
                }
                cx.notify();
            });
            self.servers_query = Some((field, sub));
        }
        window.focus(&self.focus);
        cx.notify();
    }

    /// A new database connection through SSH server `host` (its MySQL, as its user), in the editor.
    pub(super) fn new_db_on(&mut self, host: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(h) = self.config.ssh.iter().find(|h| h.id == host) else { return };
        let first = !self.config.databases.iter().any(|c| c.ssh == Some(host));
        let mut c = crate::config::DbConnection::new();
        // The first named after its server; another, by the user (its placeholder: the server's name).
        c.name = if first { format!("{} · MySQL", h.name) } else { String::new() };
        c.host = "127.0.0.1".into();
        c.port = 3306;
        c.user = if first { h.user.clone().unwrap_or_default() } else { String::new() };
        c.ssh = Some(host);
        self.open_db_editor(c, true, None, None, window, cx);
    }

    /// The hosts being checked from the page (connected once, until read).
    pub(super) fn servers_watched(&self) -> Vec<Uuid> {
        self.servers_check.keys().copied().collect()
    }

    /// Host `id` checked: once connected, or its open pane's connection asked again.
    fn check_server(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.servers_failed.remove(&id);
        self.servers_why.remove(&id);
        if let Some(m) = cx.global::<crate::ui::Shared>().health.get(id) {
            m.refresh();
        }
        self.servers_check.entry(id).or_insert_with(std::time::Instant::now);
        cx.notify();
    }

    /// The checks under way: those read kept and let go, those not answering after a while given up.
    pub(super) fn servers_tick(&mut self, cx: &mut Context<Self>) {
        let mut done = Vec::new();
        for (id, started) in &self.servers_check {
            let m = cx.global::<crate::ui::Shared>().health.get(*id);
            let read = m.as_ref().is_some_and(|m| !m.checking() && m.os().is_some() && m.stats().is_some_and(|(s, age)| s.cpu.is_some() && age < Duration::from_secs(20)));
            if read && let Some(m) = &m {
                let (stats, age) = m.stats().unwrap_or_default();
                let at = chrono::Local::now().timestamp() - age.as_secs() as i64;
                let os = m.os().map(|(o, _)| o);
                with_seen(|seen| seen.insert(*id, Seen { stats, os, at }));
                done.push((*id, true));
            } else if let Some(why) = m.as_ref().and_then(|m| m.failed()) {
                // Once: no new try until asked.
                done.push((*id, false));
                self.servers_why.insert(*id, why);
            } else if m.as_ref().is_some_and(|m| m.refused()) || started.elapsed() > Duration::from_secs(45) {
                done.push((*id, false));
            }
        }
        for (id, ok) in &done {
            self.servers_check.remove(id);
            if !ok {
                self.servers_failed.insert(*id);
            }
        }
        if done.iter().any(|(_, ok)| *ok) {
            save_seen();
        }
    }

    fn live(&self, host: &SshHost, cx: &gpui::App) -> Live {
        if matches!(host.auth_method(), SshAuth::Ask | SshAuth::Interactive) {
            return Live::Asks;
        }
        let checking = self.servers_check.contains_key(&host.id);
        let monitor = cx.global::<crate::ui::Shared>().health.get(host.id);
        if let Some(m) = &monitor {
            if m.refused() {
                return Live::Refused;
            }
            // Live: kept as the last seen.
            if let Some((s, age)) = m.stats().filter(|(_, age)| *age < Duration::from_secs(20)) {
                let os = m.os().map(|(o, _)| o);
                let at = chrono::Local::now().timestamp() - age.as_secs() as i64;
                with_seen(|seen| {
                    let os = os.clone().or_else(|| seen.get(&host.id).and_then(|s| s.os.clone()));
                    seen.insert(host.id, Seen { stats: s.clone(), os, at });
                });
                return Live::On(Box::new(s), os, m.history(), m.checking() || checking, None);
            }
        }
        // The last check failed: unreachable, whatever was read before.
        if self.servers_failed.contains(&host.id) && !checking {
            return Live::Offline;
        }
        if let Some(last) = with_seen(|seen| seen.get(&host.id).cloned()) {
            return Live::On(Box::new(last.stats), last.os, Vec::new(), checking, Some((chrono::Local::now().timestamp() - last.at).max(0)));
        }
        if checking {
            Live::Connecting
        } else if self.servers_failed.contains(&host.id) {
            Live::Offline
        } else {
            Live::Never
        }
    }

    /// Something to do on it.
    fn attention(os: Option<&OsInfo>, s: &Stats) -> bool {
        let today = chrono::Local::now().date_naive();
        let os_bad = os.is_some_and(|o| {
            o.pending.is_some_and(|n| n > 0)
                || o.reboot
                || o.failed.is_some_and(|n| n > 0)
                || crate::eol::status(&o.id, &o.version).is_some_and(|r| r.eol.passed(today))
                || cert_days(o).is_some_and(|d| d <= CERT_WARN)
        });
        os_bad
            || s.disk_percent().is_some_and(|p| p >= 85.0)
            || s.mem_percent().is_some_and(|p| p >= 90.0)
    }

    /// The page: the figures of all the servers, the filters, then a card each, by group.
    pub(super) fn servers_view(&mut self, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let theme = cx.global::<crate::ui::Look>().theme.clone();
        let yellow = if g.obsidian { colors::notice(hsla(theme.ansi[3])) } else { hsla(theme.ansi[3]) };
        let today = chrono::Local::now().date_naive();
        // Their state, worked out once.
        let hosts: Vec<(SshHost, Option<String>, Live)> = {
            let mut out: Vec<(SshHost, Option<String>, Live)> = self
                .config
                .ssh
                .iter()
                .map(|h| {
                    (
                        h.clone(),
                        self.config
                            .groups
                            .iter()
                            .find(|gr| gr.items.contains(&h.id))
                            .map(|gr| gr.name.clone()),
                        self.live(h, cx),
                    )
                })
                .collect();
            out.sort_by(|a, b| {
                (
                    a.1.is_none(),
                    a.1.clone().unwrap_or_default().to_lowercase(),
                    a.0.name.to_lowercase(),
                )
                    .cmp(&(
                        b.1.is_none(),
                        b.1.clone().unwrap_or_default().to_lowercase(),
                        b.0.name.to_lowercase(),
                    ))
            });
            out
        };
        let (mut online, mut updates, mut security, mut unsupported, mut reboots, mut offline) =
            (0, 0u32, 0u32, 0, 0, 0);
        for (_, _, live) in &hosts {
            match live {
                Live::On(_, os, _, _, _) => {
                    online += 1;
                    if let Some(o) = os {
                        updates += o.pending.unwrap_or(0);
                        security += o.security.unwrap_or(0);
                        reboots += usize::from(o.reboot);
                        unsupported += usize::from(
                            crate::eol::status(&o.id, &o.version)
                                .is_some_and(|r| r.eol.passed(today)),
                        );
                    }
                }
                Live::Offline | Live::Refused => offline += 1,
                _ => {}
            }
        }
        let filter = self.servers_filter;
        let narrow = f32::from(window.viewport_size().width) < 1300.;
        // The search: its name, address, group, system.
        let query = self.servers_query.as_ref().map(|(f, _)| f.read(cx).text().trim().to_lowercase()).unwrap_or_default();
        let found = |h: &SshHost, group: &Option<String>, live: &Live| {
            let os = match live {
                Live::On(_, Some(o), ..) => o.label(),
                _ => String::new(),
            };
            query.split_whitespace().all(|w| [h.name.to_lowercase(), address(h).to_lowercase(), group.clone().unwrap_or_default().to_lowercase(), os.to_lowercase()].iter().any(|s| s.contains(w)))
        };
        let shown: Vec<&(SshHost, Option<String>, Live)> = hosts
            .iter()
            .filter(|(h, gr, live)| found(h, gr, live))
            .filter(|(_, _, live)| match filter {
                Filter::All => true,
                Filter::Attention => {
                    matches!(live, Live::On(s, os, _, _, _) if Self::attention(os.as_ref(), s))
                }
                Filter::Offline => matches!(live, Live::Offline | Live::Refused),
                Filter::Never => matches!(live, Live::Never),
                Filter::Reachable => matches!(live, Live::On(..)),
                Filter::Updates => matches!(live, Live::On(_, Some(o), ..) if o.pending.is_some_and(|n| n > 0)),
                Filter::Security => matches!(live, Live::On(_, Some(o), ..) if o.security.is_some_and(|n| n > 0)),
                Filter::Unsupported => matches!(live, Live::On(_, Some(o), ..) if crate::eol::status(&o.id, &o.version).is_some_and(|r| r.eol.passed(today))),
                Filter::Reboots => matches!(live, Live::On(_, Some(o), ..) if o.reboot),
            })
            .collect();

        // The head: the title, the figures.
        // Each a filter: clicked, its servers only (again: all).
        let stat = |value: String, label: &'static str, color: Hsla, glyph: &'static str, f: Filter| {
            let on = filter == f;
            let card = div()
                .id(SharedString::from(format!("srv-stat-{f:?}")))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.servers_filter = if this.servers_filter == f { Filter::All } else { f };
                    cx.notify();
                }));
            if g.obsidian {
                // Straight on the background: the figure in wide letters.
                return card
                    .relative()
                    .flex_1()
                    .min_w(px(120.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(9.))
                    .flex()
                    // (Its words under the figure, no room beside.)
                    .map(|d| if narrow { d.flex_col() } else { d.items_center().gap(px(10.)) })
                    .when(on, |d| super::obsidian::raise(d, g.accent))
                    .when(!on, |d| d.hover(|s| s.bg(g.hover)))
                    .child(div().flex_none().font_family(super::obsidian::WIDE).text_size(px(28.)).line_height(px(34.)).text_color(if color == g.accent { g.text } else { color }).child(value))
                    .child(div().when(!narrow, |d| d.flex_1()).min_w_0().text_size(px(12.)).line_height(px(15.)).text_color(stone(0xc3bdd0)).child(label));
            }
            card.hover(|s| s.bg(with_alpha_hsla(color, 0.14)))
                .flex_1()
                .min_w(px(150.))
                .px(px(16.))
                .py(px(14.))
                .rounded(px(16.))
                .bg(with_alpha_hsla(color, if on { 0.18 } else { 0.08 }))
                .border_1()
                .border_color(with_alpha_hsla(color, if on { 0.9 } else { 0.3 }))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .size(px(36.))
                        .flex_none()
                        .rounded(px(12.))
                        .bg(with_alpha_hsla(color, 0.18))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(glyph, 17., color)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            text(22., g.text, value)
                                .font_weight(FontWeight::EXTRA_BOLD)
                                .line_height(px(26.)),
                        )
                        .child(text(11.5, g.muted, label)),
                )
        };
        let total = hosts.len();
        let figures = div()
            .flex()
            .flex_wrap()
            .gap(px(12.))
            .child(stat(
                format!("{online}/{total}"),
                t.srv_online,
                g.accent,
                "activity",
                Filter::Reachable,
            ))
            .child(stat(
                updates.to_string(),
                t.srv_updates,
                if updates > 0 { yellow } else { g.accent },
                "arrow-down",
                Filter::Updates,
            ))
            .child(stat(
                security.to_string(),
                t.srv_security,
                if security > 0 {
                    colors::danger()
                } else {
                    g.accent
                },
                "shield",
                Filter::Security,
            ))
            .child(stat(
                unsupported.to_string(),
                t.srv_unsupported,
                if unsupported > 0 {
                    colors::danger()
                } else {
                    g.accent
                },
                "info",
                Filter::Unsupported,
            ))
            .child(stat(
                reboots.to_string(),
                t.srv_reboots,
                if reboots > 0 { yellow } else { g.accent },
                "power",
                Filter::Reboots,
            ));
        let chip = |id: &'static str, label: String, on: bool, f: Filter| {
            div()
                .id(id)
                .h(px(28.))
                .px(px(12.))
                .rounded(px(if g.obsidian { 8. } else { 14. }))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(px(12.5))
                .border_1()
                .border_color(if on { g.accent } else { g.edge })
                .when(on, |d| d.bg(g.picked).text_color(g.accent))
                .when(!on, |d| d.bg(g.hover).hover(|s| s.bg(g.picked)))
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.servers_filter = f;
                    cx.notify();
                }))
        };
        let attention = hosts
            .iter()
            .filter(
                |(_, _, l)| matches!(l, Live::On(s, os, _, _, _) if Self::attention(os.as_ref(), s)),
            )
            .count();
        let search = self.servers_query.as_ref().map(|(f, _)| {
            let field = f.clone();
            div()
                .w(px(240.))
                .flex_none()
                .h(px(30.))
                .pl(px(10.))
                .pr(px(4.))
                .rounded(px(if g.obsidian { 8. } else { 15. }))
                .border_1()
                .border_color(g.edge)
                .bg(if g.obsidian { hex(0x000000, 0.42) } else { g.hover })
                .flex()
                .items_center()
                .text_size(px(12.5))
                .child(div().flex_1().min_w_0().overflow_hidden().child(f.clone()))
                .when(!query.is_empty(), |d| {
                    d.child(
                        div()
                            .id("srv-search-clear")
                            .size(px(20.))
                            .flex_none()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(g.picked))
                            .child(icon("x", 12., g.muted))
                            .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                                field.update(cx, |f, cx| f.set_text("", cx));
                                cx.notify();
                            })),
                    )
                })
        });
        let toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .children(search)
            .child(chip(
                "srv-all",
                format!("{}  ·  {total}", t.srv_filter_all),
                filter == Filter::All,
                Filter::All,
            ))
            .child(chip(
                "srv-attention",
                format!("{}  ·  {attention}", t.srv_filter_attention),
                filter == Filter::Attention,
                Filter::Attention,
            ))
            .child(chip(
                "srv-offline",
                format!("{}  ·  {offline}", t.srv_filter_offline),
                filter == Filter::Offline,
                Filter::Offline,
            ))
            .child(chip(
                "srv-never",
                format!("{}  ·  {}", t.srv_filter_never, hosts.iter().filter(|(_, _, l)| matches!(l, Live::Never)).count()),
                filter == Filter::Never,
                Filter::Never,
            ))
            .child(div().flex_1())
            .child(
                div()
                    .id("srv-refresh-all")
                    .h(px(30.))
                    .px(px(14.))
                    .rounded(px(15.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .when(!g.obsidian, |d| d.bg(g.hover).border_1().border_color(g.edge).hover(|s| s.bg(g.picked)))
                    .when(g.obsidian, |d| super::obsidian::raise(d.relative().rounded(px(8.)), g.accent))
                    .child(icon("refresh", 13., g.text))
                    .child(t.srv_check_all)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        let ids: Vec<Uuid> = this.config.ssh.iter().filter(|h| !matches!(h.auth_method(), SshAuth::Ask | SshAuth::Interactive)).map(|h| h.id).collect();
                        for id in ids {
                            this.check_server(id, cx);
                        }
                    })),
            )
            .child(
                div()
                    .id("srv-new")
                    .h(px(30.))
                    .px(px(14.))
                    .rounded(px(15.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .map(|d| if g.obsidian { super::obsidian::thick(d.rounded(px(8.)), g.accent) } else { d.bg(g.accent) })
                    .text_color(g.on_accent)
                    .hover(|s| s.opacity(0.9))
                    .child(icon("plus", 13., g.on_accent))
                    .child(t.island_new_ssh)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.edit_host(None, window, cx)
                    })),
            );

        // The cards, by group.
        let mut body: Vec<AnyElement> = Vec::new();
        if total == 0 {
            body.push(
                div()
                    .mt(px(30.))
                    .child(text(14., g.muted, t.island_no_ssh_open))
                    .into_any_element(),
            );
        } else if shown.is_empty() {
            body.push(
                div()
                    .mt(px(20.))
                    .child(text(13.5, g.muted, t.srv_none_here))
                    .into_any_element(),
            );
        }
        if g.obsidian {
            return self.servers_rack(g, yellow, &shown, figures.into_any_element(), toolbar.into_any_element(), body, window, cx);
        }
        let mut group: Option<Option<String>> = None;
        let mut grid: Vec<AnyElement> = Vec::new();
        let flush = |grid: &mut Vec<AnyElement>, body: &mut Vec<AnyElement>| {
            if !grid.is_empty() {
                body.push(
                    div()
                        .flex()
                        .flex_none()
                        .flex_wrap()
                        .gap_x(px(16.))
                        .mb(px(22.))
                        .children(std::mem::take(grid))
                        // Room kept for cards not there: the last row's as wide as the others.
                        .children((0..6).map(|_| div().flex_grow().flex_basis(px(CARD_W)).min_w(px(CARD_W)).h(px(0.))))
                        .into_any_element(),
                );
            }
        };
        let counts: std::collections::HashMap<String, usize> = shown.iter().fold(Default::default(), |mut m, (_, gname, _)| {
            *m.entry(gname.clone().unwrap_or_default()).or_default() += 1;
            m
        });
        for (k, (host, gname, live)) in shown.into_iter().enumerate() {
            let key = gname.clone().unwrap_or_default();
            let folded = self.servers_folded.contains(&key);
            if group.as_ref() != Some(gname) {
                flush(&mut grid, &mut body);
                let toggle = key.clone();
                body.push(
                    div()
                        .id(("srv-group", k))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .mb(px(10.))
                        .py(px(2.))
                        .cursor_pointer()
                        .rounded(px(6.))
                        .hover(|s| s.bg(g.hover))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if !this.servers_folded.remove(&toggle) {
                                this.servers_folded.insert(toggle.clone());
                            }
                            cx.notify();
                        }))
                        .child(icon(if folded { "chevron-right" } else { "chevron-down" }, 14., g.muted))
                        .child(
                            text(
                                12.,
                                g.muted,
                                gname
                                    .clone()
                                    .unwrap_or_else(|| t.share_no_group.to_owned())
                                    .to_uppercase(),
                            )
                            .font_weight(FontWeight::BOLD),
                        )
                        .child(text(11.5, with_alpha_hsla(g.muted, 0.8), counts.get(&key).copied().unwrap_or(0).to_string()))
                        .child(div().flex_1().h(px(1.)).bg(g.edge))
                        .into_any_element(),
                );
                group = Some(gname.clone());
            }
            if !folded {
                grid.push(self.server_card(g, yellow, host, live, cx));
            }
        }
        flush(&mut grid, &mut body);

        // Watched while shown: the readings come every few seconds.
        cx.global::<crate::ui::Shared>()
            .waker
            .request_repaint_after(Duration::from_secs(2));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("servers-page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(28.))
                    .pt(px(24.))
                    .pb(px(28.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div().flex().items_end().gap(px(12.)).child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    line(28., g.text, t.srv_title)
                                        .font_weight(FontWeight::EXTRA_BOLD),
                                )
                                .child(text(12.5, g.muted, t.srv_subtitle)),
                        ),
                    )
                    .child(figures.flex_none())
                    .child(toolbar.flex_none())
                    .child(div().flex_none().flex().flex_col().children(body)),
            )
            .into_any_element()
    }

    /// The Obsidienne theme's: the servers in a rack, the card of the one picked beside.
    #[allow(clippy::too_many_arguments)]
    fn servers_rack(&mut self, g: &Glass, yellow: Hsla, shown: &[&(SshHost, Option<String>, Live)], figures: AnyElement, toolbar: AnyElement, note: Vec<AnyElement>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let warm = colors::notice(hex(0xf3b35c, 1.));
        let dracula = colors::stone_worn() == crate::theme::Stone::Dracula;
        let well = hex(if dracula { 0x8be9fd } else { 0x9fd3e6 }, 1.);
        // Its lamp: something to do, not reached, not known yet; else all is well.
        let lamp = |live: &Live| match live {
            Live::On(s, os, ..) if Self::attention(os.as_ref(), s) => (warm, true),
            Live::On(..) => (well, true),
            Live::Offline | Live::Refused => (colors::danger(), true),
            Live::Connecting => (yellow, true),
            Live::Never | Live::Asks => (stone(0x8d879b), false),
        };
        let mut rows: Vec<Row> = Vec::new();
        let mut last: Option<&Option<String>> = None;
        for (host, group, live) in shown.iter().copied() {
            let key = group.clone().unwrap_or_default();
            let folded = self.servers_folded.contains(&key);
            if last != Some(group) {
                let count = shown.iter().filter(|(_, other, _)| other == group).count();
                rows.push(Row::Group { label: group.clone().unwrap_or_else(|| t.share_no_group.to_owned()), key, count, folded });
                last = Some(group);
            }
            if !folded {
                let sub = match live {
                    Live::On(_, Some(o), ..) => o.label(),
                    Live::On(..) => address(host),
                    Live::Never => t.srv_state_never.to_owned(),
                    Live::Connecting => t.srv_state_connecting.to_owned(),
                    Live::Offline => t.srv_state_offline.to_owned(),
                    Live::Refused => t.srv_state_refused.to_owned(),
                    Live::Asks => t.srv_state_asks.to_owned(),
                };
                let (led, lit) = lamp(live);
                rows.push(Row::Unit { id: host.id, name: host.name.clone(), sub, led, lit });
            }
        }
        let ids: Vec<Uuid> = rows.iter().filter_map(|r| if let Row::Unit { id, .. } = r { Some(*id) } else { None }).collect();
        let picked = self.rack_pick(&ids).and_then(|id| shown.iter().copied().find(|(h, ..)| h.id == id));
        // The room takes the light of its state (Dracula's keeps its own: the lamp tells it).
        let light = picked.map(|(_, _, live)| lamp(live)).filter(|(c, lit)| !dracula && *lit && *c != well).map(|(c, _)| (super::Page::Servers, c));
        if self.theater.page_light != light {
            self.theater.page_light = light;
            window.request_animation_frame();
        }
        let card = picked.map(|(host, _, live)| self.server_card(g, yellow, host, live, cx));
        let id = picked.map(|(h, ..)| h.id);
        // Watched while shown: the readings come every few seconds.
        cx.global::<crate::ui::Shared>().waker.request_repaint_after(Duration::from_secs(2));
        let page = div().size_full().flex().flex_col().gap(px(12.)).pt(px(2.)).child(figures).child(toolbar);
        if rows.is_empty() {
            return page.children(note).into_any_element();
        }
        page.child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .gap(px(8.))
                .child(div().w(gpui::relative(0.44)).max_w(px(580.)).flex_none().h_full().child(self.rack_view(g, rows, id, window, cx)))
                .children(card.map(|card| {
                    super::glass_panel(g)
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .rounded(px(super::slabs::RADIUS))
                        .overflow_hidden()
                        .child(div().id(SharedString::from(format!("srv-sheet-{}", id.unwrap_or_default()))).size_full().overflow_y_scroll().p(px(24.)).child(card))
                })),
        )
        .into_any_element()
    }

    fn server_card(
        &self,
        g: &Glass,
        yellow: Hsla,
        host: &SshHost,
        live: &Live,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.config.settings.language.strings();
        let id = host.id;
        let today = chrono::Local::now().date_naive();
        let units = t.health_units;
        let open = self.tabs.iter().any(|tab| tab.ssh == Some(id));
        let (os, stats) = match live {
            Live::On(s, os, _, _, _) => (os.clone(), Some(s.as_ref().clone())),
            _ => (None, None),
        };
        let (logo_color, letters) = os
            .as_ref()
            .map_or((with_alpha_hsla(g.muted, 0.6), "··".to_owned()), |o| {
                distro(&o.id, &o.name)
            });
        let accent = host.color.map(|c| colors::hsla(c)).unwrap_or(logo_color);
        // Its state, as a dot and a word.
        let (dot, state): (Hsla, &str) = match live {
            Live::On(_, _, _, _, None) => (g.accent, t.srv_state_on),
            Live::On(_, _, _, true, Some(_)) => (yellow, t.srv_state_connecting),
            Live::On(..) => (with_alpha_hsla(g.muted, 0.8), t.srv_state_seen),
            Live::Never => (with_alpha_hsla(g.muted, 0.6), t.srv_state_never),
            Live::Connecting => (yellow, t.srv_state_connecting),
            Live::Offline => (colors::danger(), t.srv_state_offline),
            Live::Refused => (colors::danger(), t.srv_state_refused),
            Live::Asks => (with_alpha_hsla(g.muted, 0.6), t.srv_state_asks),
        };
        // The system's line: up to date, updates, no longer supported.
        let release = os
            .as_ref()
            .and_then(|o| crate::eol::status(&o.id, &o.version));
        let mut chips: Vec<AnyElement> = Vec::new();
        // Each with its details on hover.
        let chip = |key: &str, label: String, color: Hsla, tip: Vec<String>| {
            let tip = SharedString::from(tip.join("\n"));
            div()
                .id(SharedString::from(format!("srv-chip-{key}-{id}")))
                .flex_none()
                .px(px(8.))
                .py(px(2.))
                .rounded(px(8.))
                .bg(with_alpha_hsla(color, 0.14))
                .border_1()
                .border_color(with_alpha_hsla(color, 0.35))
                .text_color(color)
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .cursor_default()
                .tooltip(move |_, cx| cx.new(|_| super::panebar::Tip(tip.clone())).into())
                .child(label)
                .into_any_element()
        };
        if let Some(o) = &os {
            let fr = self.config.settings.language == crate::i18n::Lang::Fr;
            let day = |d: chrono::NaiveDate| d.format(if fr { "%d/%m/%Y" } else { "%Y-%m-%d" }).to_string();
            let named = |cycle: &str, codename: &Option<String>| match codename {
                Some(c) => format!("{} {cycle} ({c})", o.name),
                None => format!("{} {cycle}", o.name),
            };
            // How old the server's list of packages is.
            let lists = o.lists_age.map(|a| {
                let text = if a > Duration::from_secs(7 * 86_400) { t.os_tip_lists } else { t.os_tip_lists_fresh };
                text.replace("{d}", &ago(a.as_secs() as i64, t).trim_start_matches("il y a ").to_owned())
            });
            // The command updating it.
            let upgrade = match o.id.as_str() {
                "debian" | "ubuntu" | "raspbian" | "linuxmint" => Some("sudo apt update && sudo apt upgrade"),
                "almalinux" | "rocky" | "centos" | "rhel" | "fedora" => Some("sudo dnf upgrade"),
                "alpine" => Some("sudo apk upgrade"),
                "arch" => Some("sudo pacman -Syu"),
                _ => None,
            };
            if let Some(r) = &release {
                if r.eol.passed(today) {
                    let mut tip = vec![t.os_tip_eol.replace("{name}", &named(&r.cycle, &r.codename)).replace("{date}", &r.eol.date().map(day).unwrap_or_default())];
                    if let Some(d) = r.extended.date().filter(|_| !r.extended.passed(today)) {
                        tip.push(t.os_tip_eol_extended.replace("{date}", &day(d)));
                    }
                    if let Some((cycle, codename)) = &r.newer {
                        tip.push(t.os_tip_newer.replace("{name}", &named(cycle, codename)));
                    }
                    chips.push(chip("eol", format!("⚠ {}", t.os_eol_badge), colors::danger(), tip));
                } else if let Some(d) = r.eol.date().filter(|d| (*d - today).num_days() <= 90) {
                    let mut tip = vec![t.os_tip_security_until.replace("{date}", &day(d))];
                    if let Some((cycle, codename)) = &r.newer {
                        tip.push(t.os_tip_newer.replace("{name}", &named(cycle, codename)));
                    }
                    chips.push(chip("eol", format!("⚠ {}", t.os_eol_soon_badge.replace("{date}", &day(d))), yellow, tip));
                }
            }
            match o.pending {
                Some(0) => {
                    let mut tip = vec![t.os_tip_up_to_date.to_owned()];
                    tip.extend(lists.clone());
                    chips.push(chip("updates", format!("✓ {}", t.os_up_to_date), g.accent, tip));
                }
                Some(n) => {
                    let security = o.security.unwrap_or(0);
                    let label = if n == 1 { t.os_pending_one.to_owned() } else { t.os_pending.replace("{n}", &n.to_string()) };
                    let mut tip = vec![t.os_tip_pending.replace("{n}", &n.to_string())];
                    if security > 0 {
                        tip.push(t.os_tip_security.replace("{n}", &security.to_string()));
                        tip.push(t.srv_tip_security.to_owned());
                    }
                    tip.extend(lists.clone());
                    if let Some(c) = upgrade {
                        tip.push(t.srv_tip_upgrade.replace("{c}", c));
                    }
                    let label = if security > 0 {
                        format!("{label} · {}", if security == n { t.srv_security_all.to_owned() } else { t.srv_security_some.replace("{n}", &security.to_string()) })
                    } else {
                        label
                    };
                    chips.push(chip("updates", label, if security > 0 { colors::danger() } else { yellow }, tip));
                }
                None => {}
            }
            if o.reboot {
                chips.push(chip("reboot", format!("↻ {}", t.os_reboot), yellow, vec![t.os_tip_reboot.to_owned(), t.srv_tip_reboot.to_owned()]));
            }
            if let Some(n) = o.failed.filter(|n| *n > 0) {
                chips.push(chip("failed", t.srv_failed.replace("{n}", &n.to_string()), colors::danger(), vec![t.srv_tip_failed.to_owned()]));
            }
            // A certificate expiring soon (Let's Encrypt renews a month before: three weeks left, it didn't).
            if let Some(days) = cert_days(o).filter(|d| *d <= CERT_WARN) {
                let label = if days < 0 { t.srv_ssl_expired.to_owned() } else { t.srv_ssl_soon.replace("{n}", &days.to_string()) };
                let mut tip = vec![t.srv_tip_ssl.to_owned()];
                tip.extend(o.certs.iter().map(|(name, at)| format!("•  {name}  —  {}", cert_day(*at, fr))));
                tip.push(t.srv_tip_ssl_renew.to_owned());
                chips.push(chip("ssl", format!("🔒 {label}"), if days <= 7 { colors::danger() } else { yellow }, tip));
            }
            if let Some(n) = o.containers.filter(|n| *n > 0) {
                chips.push(chip("containers", t.srv_containers.replace("{n}", &n.to_string()), with_alpha_hsla(g.text, 0.7), std::iter::once(t.srv_tip_containers.replace("{n}", &n.to_string())).chain(o.container_names.iter().map(|c| format!("•  {c}"))).collect()));
            }
        }
        let checking = matches!(live, Live::On(_, _, _, true, _));
        let head = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .relative()
                    .size(px(44.))
                    .flex_none()
                    .rounded(px(14.))
                    .bg(with_alpha_hsla(logo_color, 0.9))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(gpui::white())
                    .text_size(px(16.))
                    .font_weight(FontWeight::EXTRA_BOLD)
                    // Its system's logo, once read.
                    .map(|d| match &os {
                        Some(o) => d.child(icon(logo(&o.id), 26., gpui::white())),
                        None => d.child(letters.clone()),
                    })
                    .child(
                        div()
                            .absolute()
                            .bottom(px(-3.))
                            .right(px(-3.))
                            .size(px(14.))
                            .rounded_full()
                            .border_2()
                            .border_color(g.panel)
                            .bg(dot),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.))
                    .child(if g.obsidian { line(24., g.text, host.name.clone()).font_family(super::obsidian::WIDE).line_height(px(30.)) } else { line(15., g.text, host.name.clone()).font_weight(FontWeight::BOLD) })
                    .child(line(11.5, g.muted, address(host)).font_family(crate::ui::pane::mono_font()))
                    .child(line(
                        11.5,
                        if os.is_some() { g.text } else { g.muted },
                        match &os {
                            Some(o) => {
                                let codename = release
                                    .as_ref()
                                    .and_then(|r| r.codename.clone())
                                    .map(|c| format!(" ({c})"))
                                    .unwrap_or_default();
                                format!("{}{codename}", o.label())
                            }
                            None => state.to_owned(),
                        },
                    )),
            )
            .when(open, |d| {
                d.child(
                    div()
                        .flex_none()
                        .px(px(7.))
                        .py(px(1.))
                        .rounded(px(8.))
                        .bg(with_alpha_hsla(g.accent, 0.16))
                        .text_color(g.accent)
                        .text_size(px(10.5))
                        .font_weight(FontWeight::BOLD)
                        .child(t.srv_open),
                )
            });
        let mut card = div()
            .id(SharedString::from(format!("srv-{id}")))
            .group(SharedString::from(format!("srv-{id}")))
            // As wide as the row lets them all be (no room left on the right), never narrower.
            .when(!g.obsidian, |d| {
                d.flex_grow()
                    .flex_shrink_0()
                    .flex_basis(px(CARD_W))
                    .min_w(px(CARD_W))
                    .mb(px(16.))
                    .p(px(16.))
                    .rounded(px(20.))
                    .bg(with_alpha_hsla(g.hover, (g.hover.a * 1.2).min(1.0)))
                    .border_1()
                    .border_color(with_alpha_hsla(accent, 0.35))
                    .hover(|s| s.border_color(with_alpha_hsla(accent, 0.8)))
            })
            // (Obsidienne: alone on its slab.)
            .flex()
            .flex_col()
            .gap(px(if g.obsidian { 18. } else { 12. }))
            .child(head)
            .when(!chips.is_empty(), |d| {
                d.child(div().flex().flex_wrap().gap(px(6.)).children(chips))
            });
        match (live, stats) {
            (Live::On(_, _, history, _, seen), Some(s)) => {
                let cpu_detail = match (s.load, s.cores) {
                    (Some(l), Some(c)) => format!(
                        "{} {l:.2}  ·  {}",
                        t.srv_load,
                        t.srv_cores.replace("{n}", &c.to_string())
                    ),
                    (Some(l), None) => format!("{} {l:.2}", t.srv_load),
                    _ => String::new(),
                };
                let mem_detail = s
                    .mem
                    .map(|(u, tot)| {
                        format!(
                            "{} / {}",
                            crate::health::bytes(u, units),
                            crate::health::bytes(tot, units)
                        )
                    })
                    .unwrap_or_default();
                let disk_detail = s
                    .disk
                    .as_ref()
                    .map(|(u, tot, m)| {
                        format!(
                            "{m}  ·  {} / {}",
                            crate::health::bytes(*u, units),
                            crate::health::bytes(*tot, units)
                        )
                    })
                    .unwrap_or_default();
                card = card
                    .child(
                        div()
                            .flex()
                            .when(g.obsidian, |d| d.flex_wrap())
                            .gap(px(14.))
                            .child(gauge(g, yellow, "CPU", s.cpu, cpu_detail))
                            .child(gauge(g, yellow, "RAM", s.mem_percent(), mem_detail))
                            .child(gauge(
                                g,
                                yellow,
                                t.resources_disk,
                                s.disk_percent(),
                                disk_detail,
                            )),
                    )
                    // Several disks: each, fullest first.
                    .when(s.disks.len() > 1, |d| {
                        let mut disks = s.disks.clone();
                        disks.sort_by(|a, b| {
                            let p = |x: &(u64, u64, String)| if x.1 > 0 { x.0 as f64 / x.1 as f64 } else { 0.0 };
                            p(b).total_cmp(&p(a))
                        });
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(5.))
                                .px(px(10.))
                                .py(px(8.))
                                .rounded(px(10.))
                                .bg(with_alpha_hsla(g.panel, 0.5))
                                .child(text(10.5, g.muted, t.srv_disks.to_uppercase()).font_weight(FontWeight::BOLD))
                                .children(disks.into_iter().map(|(used, total, mount)| {
                                    let p = if total > 0 { used as f32 * 100.0 / total as f32 } else { 0.0 };
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(line(11.5, g.text, mount).font_family(crate::ui::pane::mono_font()).w(px(96.)).flex_none())
                                        .child(div().flex_1().h(px(5.)).rounded(px(3.)).bg(g.hover).child(div().h_full().rounded(px(3.)).bg(level(g, yellow, p)).w(gpui::relative(p / 100.0))))
                                        .child(text(11., g.muted, format!("{} / {}", crate::health::bytes(used, units), crate::health::bytes(total, units))).w(px(104.)).flex_none().text_right().whitespace_nowrap())
                                        .child(text(11.5, level(g, yellow, p), format!("{p:.0} %")).w(px(36.)).flex_none().text_right().font_weight(FontWeight::BOLD))
                                })),
                        )
                    })
                    // The curve: live only.
                    .when(history.len() >= 3, |d| {
                        d.child(
                            div()
                                .rounded(px(10.))
                                .bg(with_alpha_hsla(g.panel, 0.5))
                                .py(px(4.))
                                .child(curve(g, history)),
                        )
                    });
                // The rest, in small.
                let mut facts: Vec<(&'static str, String)> = Vec::new();
                if let Some(secs) = seen {
                    facts.push((t.srv_seen, ago(*secs, t)));
                }
                // The last check failed: these readings are older.
                if let Some(why) = self.servers_why.get(&id).filter(|_| self.servers_failed.contains(&id)) {
                    facts.push((t.srv_state_offline, why.clone()));
                }
                if let Some(up) = s.uptime {
                    facts.push((t.srv_uptime, uptime(up, t)));
                }
                if let Some(o) = &os {
                    if !o.ip.is_empty() {
                        facts.push(("IP", o.ip.clone()));
                    }
                    if !o.kernel.is_empty() {
                        facts.push((
                            t.srv_kernel,
                            format!("{} {}", o.kernel, o.arch).trim().to_owned(),
                        ));
                    }
                    if !o.cpu_model.is_empty() {
                        facts.push(("CPU", o.cpu_model.clone()));
                    }
                    if let Some((name, at)) = o.first_cert() {
                        let fr = self.config.settings.language == crate::i18n::Lang::Fr;
                        let first = format!("{name} : {}", cert_day(*at, fr));
                        facts.push((t.srv_ssl, if o.certs.len() == 1 { first } else { format!("{} · {first}", o.certs.len()) }));
                    }
                    if let Some(d) = release
                        .as_ref()
                        .and_then(|r| r.eol.date())
                        .filter(|d| *d >= today)
                    {
                        facts.push((
                            t.srv_support_until,
                            d.format(if self.config.settings.language == crate::i18n::Lang::Fr {
                                "%d/%m/%Y"
                            } else {
                                "%Y-%m-%d"
                            })
                            .to_string(),
                        ));
                    }
                }
                card = card.child(div().flex().flex_col().gap(px(3.)).children(
                    facts.into_iter().map(|(k, v)| {
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(text(11.5, g.muted, k).w(px(112.)).flex_none().whitespace_nowrap())
                            .child(line(11.5, g.text, v).flex_1().min_w_0())
                            .into_any_element()
                    }),
                ));
            }
            (Live::Asks, _) => card = card.child(text(12., g.muted, t.srv_asks_note)),
            (Live::Refused, _) => {
                card = card.child(text(12., colors::danger(), t.srv_refused_note))
            }
            (Live::Offline, _) => {
                card = card.child(text(12., g.muted, t.srv_offline_note));
                if let Some(why) = self.servers_why.get(&id) {
                    card = card.child(line(11., colors::danger(), why.clone()).font_family(crate::ui::pane::mono_font()));
                }
            }
            (Live::Never, _) => card = card.child(text(12., g.muted, t.srv_never_note)),
            _ => {
                card = card.child(
                    div()
                        .h(px(60.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(text(12., g.muted, t.srv_state_connecting)),
                )
            }
        }
        // Its databases: those saved through it, and the server found on it when none is.
        let saved: Vec<(Uuid, String)> = self
            .config
            .databases
            .iter()
            .filter(|c| c.ssh == Some(id))
            .map(|c| (c.id, c.name.clone()))
            .collect();
        let found = os.as_ref().and_then(|o| o.mysql_label());
        if !saved.is_empty() || found.is_some() {
            let pill = |key: String, label: String, primary: bool| {
                div()
                    .id(SharedString::from(key))
                    .h(px(26.))
                    .px(px(10.))
                    .rounded(px(9.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .whitespace_nowrap()
                    .border_1()
                    .map(|d| {
                        if primary {
                            d.border_color(with_alpha_hsla(g.accent, 0.5))
                                .bg(with_alpha_hsla(g.accent, 0.12))
                                .text_color(g.accent)
                                .hover(|s| s.bg(with_alpha_hsla(g.accent, 0.22)))
                        } else {
                            d.border_color(g.edge).bg(g.hover).hover(|s| s.bg(g.picked))
                        }
                    })
                    .child(icon(
                        "database",
                        12.,
                        if primary { g.accent } else { g.text },
                    ))
                    .child(label)
            };
            let mut pills: Vec<AnyElement> = saved
                .iter()
                .map(|(db, name)| {
                    let db = *db;
                    pill(format!("srv-db-{db}"), name.clone(), false)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.open_item(db, window, cx)
                        }))
                        .into_any_element()
                })
                .collect();
            // A connection made through it: the first one, or another access (another user, another database).
            let (label, primary) = match (&found, saved.is_empty()) {
                (Some(l), true) => (t.srv_db_open.replace("{db}", l), true),
                _ => (format!("+ {}", t.srv_db_add), false),
            };
            pills.push(
                pill(format!("srv-db-new-{id}"), label, primary)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.new_db_on(id, window, cx)))
                    .into_any_element(),
            );
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                text(10.5, g.muted, t.db_section.to_uppercase())
                                    .font_weight(FontWeight::BOLD),
                            )
                            .when_some(found.clone().filter(|_| !saved.is_empty()), |d, l| {
                                d.child(text(10.5, g.muted, format!("·  {l}")))
                            }),
                    )
                    .child(div().flex().flex_wrap().gap(px(6.)).children(pills)),
            );
        }
        // The buttons.
        let button = |key: &str, glyph: &'static str, label: &'static str, primary: bool| {
            div()
                .id(SharedString::from(format!("srv-{key}-{id}")))
                .h(px(30.))
                .px(px(12.))
                .rounded(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .text_size(px(12.5))
                .when(primary, |d| {
                    d.flex_1()
                        .justify_center()
                        .map(|d| if g.obsidian { super::obsidian::thick(d, g.accent) } else { d.bg(g.accent) })
                        .text_color(g.on_accent)
                        .font_weight(FontWeight::SEMIBOLD)
                        .hover(|s| s.opacity(0.9))
                })
                .when(!primary && g.obsidian, |d| super::obsidian::raise(d.relative(), g.accent))
                .when(!primary && !g.obsidian, |d| d.bg(g.hover).hover(|s| s.bg(g.picked)))
                .child(icon(glyph, 13., if primary { g.on_accent } else { g.text }))
                .child(label)
        };
        let watched = !matches!(live, Live::Asks);
        card.child(
            div()
                .flex()
                .gap(px(8.))
                .mt(px(2.))
                .child(
                    button(
                        "connect",
                        "terminal",
                        t.srv_connect,
                        true,
                    )
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, window, cx| this.open_item(id, window, cx),
                    )),
                )
                .when(watched, |d| {
                    d.child(
                        button(
                            "check",
                            "refresh",
                            if checking { t.os_checking } else { t.srv_check },
                            false,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.check_server(id, cx))),
                    )
                })
                .child(
                    button("edit", "pencil", t.edit_short, false).on_click(cx.listener(
                        move |this, _: &ClickEvent, window, cx| {
                            this.edit_host(Some(id), window, cx)
                        },
                    )),
                ),
        )
        .into_any_element()
    }
}
