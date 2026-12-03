//! Closing what still runs: a pane, a tab, the window or Ronnie with a program at work in it (or an
//! SSH connection open) asks first, naming what would stop.

use gpui::{Context, Window};

use super::Shell;
use super::overlays::Confirm;
use crate::pane::PaneId;

/// What is being closed.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Closing {
    Pane(usize, PaneId),
    Tab(usize),
    Window,
    Quit,
    /// Quitting for the new instance (an update installed) to start.
    Restart,
    /// Every SSH tab (true), or every terminal tab (false: neither SSH nor a database).
    All(bool),
}

impl Shell {
    /// What closing these panes of tab `index` (all of them if None) would interrupt.
    pub(super) fn busy(&self, index: usize, panes: Option<&[PaneId]>, cx: &gpui::App) -> Vec<String> {
        let Some(tab) = self.tabs.get(index) else { return Vec::new() };
        let title = tab.title(cx);
        let mut busy = Vec::new();
        for (id, pane) in &tab.panes {
            if panes.is_some_and(|p| !p.contains(id)) {
                continue;
            }
            let term = &pane.read(cx).term;
            if term.has_exited() {
                continue;
            }
            if tab.ssh.is_some() {
                busy.push(format!("{title}  ·  ssh"));
            } else if let Some(program) = term.foreground() {
                // The folder tells apart several panes running the same program.
                match term.cwd().and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned())) {
                    Some(dir) => busy.push(format!("{title}  ·  {program}  ({dir})")),
                    None => busy.push(format!("{title}  ·  {program}")),
                }
            }
        }
        busy.sort();
        busy
    }

    /// The tabs `Closing::All(ssh)` closes.
    pub(super) fn tabs_of(&self, ssh: bool) -> Vec<usize> {
        (0..self.tabs.len()).filter(|&i| if ssh { self.tabs[i].ssh.is_some() } else { self.tabs[i].ssh.is_none() && self.tabs[i].db.is_none() }).collect()
    }

    /// Everything running in this window's tabs.
    pub(super) fn busy_all(&self, cx: &gpui::App) -> Vec<String> {
        (0..self.tabs.len()).flat_map(|i| self.busy(i, None, cx)).collect()
    }

    /// Closes right away, or asks first when that would interrupt running programs.
    pub(super) fn request_close(&mut self, what: Closing, window: &mut Window, cx: &mut Context<Self>) {
        let mut busy = match what {
            Closing::Pane(index, id) => self.busy(index, Some(&[id]), cx),
            Closing::Tab(index) => self.busy(index, None, cx),
            Closing::Window | Closing::Quit | Closing::Restart => self.busy_all(cx),
            // Every tab closed is named, what runs in it beside; always asked.
            Closing::All(ssh) => self
                .tabs_of(ssh)
                .into_iter()
                .map(|i| {
                    let running = if ssh { Vec::new() } else { self.busy(i, None, cx) };
                    if running.is_empty() { self.tabs[i].title(cx) } else { running.join(", ") }
                })
                .collect(),
        };
        if let Closing::All(_) = what {
            if !busy.is_empty() {
                self.confirm = Some(Confirm::Close { what, busy, dont_ask: false });
                cx.notify();
            }
            return;
        }
        if matches!(what, Closing::Quit | Closing::Restart) {
            // The other windows too (this one is being updated: it doesn't read itself).
            for handle in cx.windows().into_iter().filter_map(|w| w.downcast::<Shell>()) {
                if let Ok(shell) = handle.read(cx) {
                    busy.extend(shell.busy_all(cx));
                }
            }
        }
        let skip = matches!(what, Closing::Pane(..) | Closing::Tab(_)) && !self.config.settings.confirm_close_busy;
        if busy.is_empty() || skip {
            self.do_close(what, window, cx);
        } else {
            self.confirm = Some(Confirm::Close { what, busy, dont_ask: false });
            cx.notify();
        }
    }

    pub(super) fn do_close(&mut self, what: Closing, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Closing::Pane(index, id) => self.remove_pane(index, id, window, cx),
            Closing::Tab(index) => self.close_tab(index, window, cx),
            Closing::Window => {
                self.close_confirmed = true;
                window.remove_window();
            }
            Closing::Quit => cx.quit(),
            Closing::Restart => self.restart(cx),
            Closing::All(ssh) => {
                for i in self.tabs_of(ssh).into_iter().rev() {
                    self.close_tab(i, window, cx);
                }
            }
        }
    }

    /// Everything saved (every window's tabs and screens), the new instance started, this one quits.
    fn restart(&mut self, cx: &mut Context<Self>) {
        self.save_scrollbacks(true, cx);
        self.sync(cx);
        for handle in cx.windows().into_iter().filter_map(|w| w.downcast::<Shell>()) {
            let _ = handle.update(cx, |shell, _, cx| {
                shell.save_scrollbacks(true, cx);
                shell.sync(cx);
            });
        }
        let shared = cx.global_mut::<crate::ui::Shared>();
        let errors = shared.save();
        self.errors.extend(errors);
        match cx.global_mut::<crate::ui::Shared>().hand_over() {
            Ok(()) => cx.quit(),
            Err(e) => {
                let t = self.config.settings.language.strings();
                self.errors.push(format!("{} : {e:#}", t.update_failed));
                cx.notify();
            }
        }
    }

    /// The window's close button: asks first when something runs in it.
    pub(super) fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.close_confirmed || self.busy_all(cx).is_empty() {
            return true;
        }
        self.request_close(Closing::Window, window, cx);
        false
    }
}
