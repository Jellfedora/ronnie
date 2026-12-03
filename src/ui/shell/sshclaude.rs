//! The Claude button of an SSH pane's bar: Claude Code on the server, in the shell's folder, leaving no
//! conversation there (see crate::sshclaude); the conversations brought back are listed to take one up
//! again, as for a local pane.

use std::time::{Duration, Instant};

use gpui::{Context, Pixels, Point, Window};

use super::Shell;
use crate::pane::PaneId;
use crate::sshclaude::{Event, Texts};

impl Shell {
    /// The SSH host of the tab in front, as saved.
    fn front_host(&self) -> Option<crate::ssh::SshHost> {
        let id = self.tabs.get(self.active)?.ssh?;
        self.config.ssh.iter().find(|h| h.id == id).cloned()
    }

    /// The Claude button of SSH pane `id` clicked: the pane brought forward when Claude Code runs there,
    /// else the conversations brought back from this folder listed, or Claude Code started.
    pub(super) fn ssh_claude_button(&mut self, id: PaneId, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.claude_list.take().is_some_and(|l| l.pane() == id) {
            cx.notify();
            return;
        }
        let Some(host) = self.front_host() else { return };
        if self.ssh_claude.runs_in(id) {
            self.focus_pane(window, cx);
            return;
        }
        let root = crate::sshclaude::root(host.id);
        let dir = self.ssh_claude_dir(id, host.id, cx);
        match (root, dir) {
            (Some(root), Some(dir)) if crate::claude::has_sessions(Some(&root), &dir) => self.open_claude_list(id, at, vec![Some(root)], dir, window, cx),
            _ => self.ssh_claude_launch(id, None, window, cx),
        }
    }

    /// The folder of SSH pane `id` on the server, as an absolute path (once the server's home is known).
    fn ssh_claude_dir(&self, id: PaneId, host: uuid::Uuid, cx: &gpui::App) -> Option<std::path::PathBuf> {
        let pane = self.tabs.get(self.active)?.panes.get(&id)?;
        let dir = pane.read(cx).term.reported_cwd()?;
        self.ssh_claude.absolute(host, &dir).map(std::path::PathBuf::from)
    }

    /// Claude Code started on the server in SSH pane `id`, taking up conversation `session`.
    pub(super) fn ssh_claude_launch(&mut self, id: PaneId, session: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(host) = self.front_host() else { return };
        let Some(pane) = self.tabs.get(self.active).and_then(|t| t.panes.get(&id)).cloned() else { return };
        if !pane.read(cx).term.ready_for_commands(Duration::ZERO, false) {
            self.ssh_claude.fail(t.ssh_claude_not_ready.to_owned());
            cx.notify();
            return;
        }
        let root = crate::sshclaude::root(host.id);
        let dir = self.ssh_claude_dir(id, host.id, cx);
        let resume = session.as_deref().and_then(|s| crate::claude::session_file(root.as_deref(), dir.as_deref()?, s).ok());
        let shared = cx.global::<crate::ui::Shared>();
        let (waker, askpass) = (shared.waker.clone(), shared.askpass.clone());
        let texts = Texts { installing: t.ssh_claude_installing, missing: t.ssh_claude_missing };
        self.ssh_claude.start(&waker, host, askpass, id, session, resume, texts);
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// What the runs on the servers did: the line typed in their pane once ready, a failure told; a run
    /// ended (or its connection lost), its conversations brought back and wiped from the server.
    pub(super) fn ssh_claude_poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waker = cx.global::<crate::ui::Shared>().waker.clone();
        let askpass = cx.global::<crate::ui::Shared>().askpass.clone();
        let mut sweeps = Vec::new();
        for tab in self.tabs.iter().filter(|t| t.ssh.is_some()) {
            for (&id, pane) in &tab.panes {
                let (exited, done) = pane.read(cx).term.has_exited().then_some((true, false)).unwrap_or_else(|| (false, !pane.read(cx).term.take_claude_done().is_empty()));
                if exited || done {
                    self.ssh_claude.ended(id);
                }
                if done && let Some(host) = tab.ssh.and_then(|h| self.config.ssh.iter().find(|x| x.id == h)) {
                    sweeps.push(host.clone());
                }
            }
        }
        for host in sweeps {
            self.ssh_claude.sweep(&waker, host, askpass.clone());
        }
        let t = self.config.settings.language.strings();
        for event in self.ssh_claude.take() {
            match event {
                Event::Ready { pane, typed } => {
                    self.claude_typing.push((pane, typed, Instant::now()));
                    self.focus_pane(window, cx);
                }
                Event::Failed(body) => self.notice(false, t.ssh_claude_failed.to_owned(), body, None, true),
            }
        }
    }
}
