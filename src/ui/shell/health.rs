//! The health of the SSH servers open in a tab (in any window): watched in the background (see
//! crate::health), shown as a badge in their panes' bar, and a disk almost full told once.

use std::collections::HashSet;
use std::time::Duration;

use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px};
use uuid::Uuid;

use super::Shell;
use super::panebar::Tip;
use crate::pane::PaneId;
use crate::ui::colors::{self, Glass, hsla};

impl Shell {
    /// Every second: the servers with a live SSH pane in this window, joined with the other windows', are
    /// watched; a disk past 90 % is told (again only once back under 85 %).
    pub(super) fn watch_servers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on = self.config.settings.server_health;
        // The servers with a live pane, and those checked from the SSH home (until read).
        self.servers_tick(cx);
        let mut open: HashSet<Uuid> = self.tabs.iter().filter(|t| t.panes.values().any(|p| !p.read(cx).term.has_exited())).filter_map(|t| t.ssh).collect();
        open.extend(self.servers_watched());
        let slot = self.slot;
        let shared = cx.global_mut::<crate::ui::Shared>();
        if !on {
            shared.health_open.clear();
            shared.health.clear();
            return;
        }
        shared.health_open.insert(slot, open);
        // Windows closed meanwhile: forgotten.
        let windows: HashSet<u64> = shared.windows.keys().copied().chain([slot]).collect();
        shared.health_open.retain(|s, _| windows.contains(s));
        let ids: HashSet<Uuid> = shared.health_open.values().flatten().copied().collect();
        let hosts: Vec<crate::ssh::SshHost> = self.config.ssh.iter().filter(|h| ids.contains(&h.id)).cloned().collect();
        let refs: Vec<&crate::ssh::SshHost> = hosts.iter().collect();
        let (askpass, waker) = (shared.askpass.clone(), shared.waker.clone());
        shared.health.keep(&refs, &askpass, &waker);

        let mut full = Vec::new();
        let mut alerted = std::mem::take(&mut shared.disk_alerted);
        for (host, monitor) in shared.health.iter() {
            let Some((stats, _)) = monitor.stats() else { continue };
            let Some(percent) = stats.disk_percent() else { continue };
            if percent >= 90.0 && alerted.insert(host.id) {
                let mount = stats.disk.map(|(_, _, m)| m).unwrap_or_default();
                full.push((host.id, host.name.clone(), mount, percent));
            } else if percent < 85.0 {
                alerted.remove(&host.id);
            }
        }
        shared.disk_alerted = alerted;
        let t = self.config.settings.language.strings();
        let focused = window.is_window_active();
        let style = self.config.settings.notify_style;
        for (id, name, mount, percent) in full {
            let body = t.health_disk_full_body.replace("{host}", &name).replace("{m}", &mount).replace("{p}", &format!("{percent:.0}"));
            let pane = self.tabs.iter().find(|t| t.ssh == Some(id)).map(|t| t.focused);
            let toast = pane.is_some() && focused && style.in_app();
            if !focused || style.system() || pane.is_none() {
                crate::notify::send(t.health_disk_full, &body);
            }
            if pane.is_some() {
                self.notice(false, t.health_disk_full.to_owned(), body, pane, toast);
            }
        }
    }

    /// The server's system in an SSH pane's bar (« Debian 12.8 ✓ », « Debian 12.8 · 14 mises à jour »):
    /// green when up to date, yellow with updates waiting, red with security fixes or a restart asked;
    /// the details in its tooltip. None until read.
    pub(super) fn os_badge(&self, host: Uuid, id: PaneId, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let monitor = cx.global::<crate::ui::Shared>().health.get(host)?;
        let checking = monitor.checking();
        let (os, age) = monitor.os()?;
        let theme = cx.global::<crate::ui::Look>().theme.clone();
        let t = self.config.settings.language.strings();
        let ago = |d: Duration| {
            let s = d.as_secs();
            if s >= 86_400 { format!("{} j", s / 86_400) } else if s >= 3600 { format!("{} h", s / 3600) } else { format!("{} min", (s / 60).max(1)) }
        };
        let security = os.security.unwrap_or(0);
        let (color, state) = match os.pending {
            Some(0) if !os.reboot => (g.accent, format!("✓ {}", t.os_up_to_date)),
            Some(0) => (colors::danger(), format!("↻ {}", t.os_reboot)),
            Some(n) => {
                let color = if security > 0 || os.reboot { colors::danger() } else { hsla(theme.ansi[3]) };
                let count = if n == 1 { t.os_pending_one.to_owned() } else { t.os_pending.replace("{n}", &n.to_string()) };
                (color, if os.reboot { format!("{count} · ↻") } else { count })
            }
            None => (g.muted, String::new()),
        };
        // The release itself: still looked after, or not (endoflife.date).
        let release = crate::eol::status(&os.id, &os.version);
        let today = chrono::Local::now().date_naive();
        let fr = self.config.settings.language == crate::i18n::Lang::Fr;
        let day = |d: chrono::NaiveDate| d.format(if fr { "%d/%m/%Y" } else { "%Y-%m-%d" }).to_string();
        let ended = release.as_ref().is_some_and(|r| r.eol.passed(today));
        let ends_soon = release.as_ref().and_then(|r| r.eol.date()).filter(|d| !ended && (*d - today).num_days() <= 90);
        let (color, state) = if ended {
            (colors::danger(), format!("⚠ {}", t.os_eol_badge))
        } else if let Some(d) = ends_soon {
            (hsla(theme.ansi[3]), format!("{state}  ·  ⚠ {}", t.os_eol_soon_badge.replace("{date}", &day(d))).trim_start_matches("  ·  ").to_owned())
        } else {
            (color, state)
        };
        let mut tip = vec![t.os_title.to_owned(), os.label()];
        if let Some(r) = &release {
            let named = |cycle: &str, codename: &Option<String>| match codename {
                Some(c) => format!("{} {cycle} ({c})", os.name),
                None => format!("{} {cycle}", os.name),
            };
            match r.eol {
                when if when.passed(today) => {
                    let since = when.date().map(day).unwrap_or_default();
                    tip.push(t.os_tip_eol.replace("{name}", &named(&r.cycle, &r.codename)).replace("{date}", &since));
                    if let Some(d) = r.extended.date().filter(|_| !r.extended.passed(today)) {
                        tip.push(t.os_tip_eol_extended.replace("{date}", &day(d)));
                    }
                }
                when => {
                    if let Some(d) = when.date() {
                        tip.push(t.os_tip_security_until.replace("{date}", &day(d)));
                    }
                }
            }
            if let Some(latest) = r.latest.as_ref().filter(|l| **l != os.version && l.starts_with(&r.cycle)) {
                tip.push(t.os_tip_point.replace("{v}", latest));
            }
            if let Some((cycle, codename)) = &r.newer {
                tip.push(t.os_tip_newer.replace("{name}", &named(cycle, codename)));
            }
        }
        match os.pending {
            Some(0) => tip.push(t.os_tip_up_to_date.to_owned()),
            Some(n) => {
                tip.push(t.os_tip_pending.replace("{n}", &n.to_string()));
                if security > 0 {
                    tip.push(t.os_tip_security.replace("{n}", &security.to_string()));
                }
            }
            None => tip.push(t.os_tip_unknown.to_owned()),
        }
        if os.reboot {
            tip.push(t.os_tip_reboot.to_owned());
        }
        if let Some(lists) = os.lists_age {
            let text = if lists > Duration::from_secs(7 * 86_400) { t.os_tip_lists } else { t.os_tip_lists_fresh };
            tip.push(text.replace("{d}", &ago(lists)));
        }
        tip.push(t.os_tip_checked.replace("{d}", &ago(age)));
        tip.push(t.os_tip_click.to_owned());
        let tip = SharedString::from(tip.join("\n"));
        let label = if checking {
            format!("{}  ·  {}", os.label(), t.os_checking)
        } else if state.is_empty() {
            os.label()
        } else {
            format!("{}  ·  {state}", os.label())
        };
        Some(
            div()
                .id(("b-os", id as usize))
                .cursor_pointer()
                .when(checking, |d| d.opacity(0.6))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                // A click: looked at again now.
                .on_click(cx.listener(move |_, _: &gpui::ClickEvent, _, cx| {
                    if let Some(m) = cx.global::<crate::ui::Shared>().health.get(host) {
                        m.refresh();
                    }
                    cx.notify();
                }))
                .flex_none()
                .px(px(9.))
                .py(px(2.))
                .rounded(px(7.))
                .border_1()
                .border_color(super::with_alpha_hsla(color, 0.5))
                .bg(super::with_alpha_hsla(color, 0.1))
                .text_color(color)
                .text_size(px(12.))
                .whitespace_nowrap()
                .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
                .child(label)
                .into_any_element(),
        )
    }

    /// The badge of the server's health in an SSH pane's bar: processor, memory, fullest disk; the rest
    /// in its tooltip. None until the first reading.
    pub(super) fn health_badge(&self, host: Uuid, id: PaneId, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (s, age) = cx.global::<crate::ui::Shared>().health.get(host)?.stats()?;
        let theme = cx.global::<crate::ui::Look>().theme.clone();
        let t = self.config.settings.language.strings();
        let (mem, disk) = (s.mem_percent(), s.disk_percent());
        // The processor busy for a moment is nothing to worry about: yellow at most.
        let worst = mem.into_iter().chain(disk).fold(0.0, f32::max);
        let color = if worst >= 90.0 { colors::danger() } else if worst >= 80.0 || s.cpu.is_some_and(|c| c >= 90.0) { hsla(theme.ansi[3]) } else { g.accent };
        // Not heard from for a while (network down, server busy): faded.
        let stale = age > Duration::from_secs(20);
        let mut parts = Vec::new();
        match (s.cpu, s.load) {
            (Some(cpu), _) => parts.push(format!("CPU {cpu:.0} %")),
            (None, Some(load)) => parts.push(format!("load {load:.2}")),
            _ => {}
        }
        if let Some(p) = mem {
            parts.push(format!("RAM {p:.0} %"));
        }
        if let (Some(p), Some((_, _, mount))) = (disk, &s.disk) {
            parts.push(format!("{mount} {p:.0} %"));
        }
        if parts.is_empty() {
            return None;
        }
        let units = t.health_units;
        let mut tip = vec![t.health_title.to_owned()];
        if let Some(cpu) = s.cpu {
            tip.push(t.health_cpu.replace("{p}", &format!("{cpu:.0}")));
        }
        if let Some(load) = s.load {
            let cores = s.cores.map(|n| t.health_cores.replace("{n}", &n.to_string())).unwrap_or_default();
            tip.push(format!("{}{cores}", t.health_load.replace("{l}", &format!("{load:.2}"))));
        }
        if let (Some((used, total)), Some(p)) = (s.mem, mem) {
            tip.push(t.health_mem.replace("{u}", &crate::health::bytes(used, units)).replace("{t}", &crate::health::bytes(total, units)).replace("{p}", &format!("{p:.0}")));
        }
        let disk_line = |text: &str, (used, total, mount): &(u64, u64, String)| {
            text.replace("{m}", mount).replace("{u}", &crate::health::bytes(*used, units)).replace("{t}", &crate::health::bytes(*total, units)).replace("{p}", &format!("{:.0}", *used as f32 * 100.0 / *total as f32))
        };
        if !s.disks.is_empty() {
            tip.push(t.health_disks.to_owned());
            tip.extend(s.disks.iter().map(|d| disk_line(t.health_disks_line, d)));
        } else if let Some(d) = &s.disk {
            tip.push(disk_line(t.health_disk, d));
        }
        if let Some(up) = s.uptime {
            let (d, h, m) = (up.as_secs() / 86400, up.as_secs() / 3600 % 24, up.as_secs() / 60 % 60);
            let text = if d > 0 { t.health_days.replace("{d}", &d.to_string()).replace("{h}", &h.to_string()) } else { t.health_hours.replace("{h}", &h.to_string()).replace("{m}", &m.to_string()) };
            tip.push(t.health_uptime.replace("{d}", &text));
        }
        tip.push(t.health_read.replace("{n}", &age.as_secs().to_string()));
        let tip = SharedString::from(tip.join("\n"));
        Some(
            div()
                .id(("b-health", id as usize))
                .flex_none()
                .px(px(9.))
                .py(px(2.))
                .rounded(px(7.))
                .border_1()
                .border_color(super::with_alpha_hsla(color, 0.5))
                .bg(super::with_alpha_hsla(color, 0.1))
                .text_color(color)
                .font_family(crate::ui::pane::mono_font())
                .text_size(px(12.))
                .whitespace_nowrap()
                .when(stale, |d| d.opacity(0.5))
                .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
                .child(parts.join("  "))
                .into_any_element(),
        )
    }
}
