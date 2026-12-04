//! What Claude asks from a pane (see `crate::drive`), done in the window holding the pane concerned:
//! panes and tabs made or changed in the background, and what would change the view proposed in a
//! notice the user accepts or not. And Claude Code's own events (done, waiting for an answer), told.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use uuid::Uuid;

use super::notices::Lead;
use super::{Shell, Tab};
use crate::config::{Layout, Profile, TabState};
use crate::drive::{Ask, Asked, NewProfile, View};
use crate::pane::{Axis, Direction, PaneId};
use crate::ui::Shared;

/// A word the shell reads as it is.
fn quoted(text: &str) -> String {
    if cfg!(windows) { format!("'{}'", text.replace('\'', "''")) } else { format!("'{}'", text.replace('\'', "'\\''")) }
}

/// The Node.js versions installed, for Claude.
fn installed_text() -> String {
    let installed = crate::node::installed();
    if installed.is_empty() { "none is: `ronnie node install vX.Y.Z`".into() } else { format!("installed: {}", installed.join(", ")) }
}

/// The panes of a saved layout, in order.
fn layout_panes(layout: &Layout, out: &mut Vec<Option<PathBuf>>) {
    match layout {
        Layout::Pane { cwd, .. } => out.push(cwd.clone()),
        Layout::Split { a, b, .. } => {
            layout_panes(a, out);
            layout_panes(b, out);
        }
    }
}

/// Panes `panes` side by side (or one under the other), each taking the same room.
fn row_of(mut panes: Vec<Layout>, axis: Axis) -> Layout {
    if panes.len() <= 1 {
        return panes.pop().unwrap_or_default();
    }
    let n = panes.len() as f32;
    let first = panes.remove(0);
    Layout::Split { axis, ratio: 1.0 / n, a: Box::new(first), b: Box::new(row_of(panes, axis)) }
}

fn color(hex: &Option<String>) -> Result<Option<ecolor::Color32>, String> {
    match hex {
        Some(hex) => {
            let digits = hex.trim_start_matches('#');
            let v = u32::from_str_radix(digits, 16).ok().filter(|_| digits.len() == 6).ok_or_else(|| format!("{hex}: a color is #rrggbb"))?;
            Ok(Some(ecolor::Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)))
        }
        None => Ok(None),
    }
}

/// The pane `id` in `tabs`: its tab's index.
fn tab_of(tabs: &[Tab], id: PaneId) -> Option<usize> {
    tabs.iter().position(|t| t.layout.leaves().contains(&id))
}

impl Shell {
    /// The pane whose RONNIE_PANE is `token`, in this window.
    fn pane_by_token(&self, token: &str, cx: &gpui::App) -> Option<PaneId> {
        self.tabs.iter().flat_map(|t| &t.panes).find(|(_, p)| p.read(cx).term.token() == Some(token)).map(|(id, _)| *id)
    }

    /// Every second: Claude's events and asks for this window, the lines waiting for new panes.
    pub(super) fn claude_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.claude_events(window, cx);
        let mine: Vec<Asked> = {
            let queue = cx.global::<Shared>().claude_asks.clone();
            let Ok(mut queue) = queue.lock() else { return };
            let mut mine = Vec::new();
            let mut k = 0;
            while k < queue.len() {
                let (asked, at) = &queue[k];
                let target = match &asked.ask {
                    Ask::Type { pane, .. } | Ask::Keys { pane, .. } | Ask::Cd { pane, .. } | Ask::Output { pane, .. } | Ask::Node { pane, .. } | Ask::Rename { pane, .. } | Ask::Close { pane } => Some(*pane),
                    Ask::Run { into: Some(pane), .. } | Ask::Show { what: View::Pane(pane) } => Some(*pane),
                    _ => None,
                };
                let target = target.or_else(|| self.pane_by_token(&asked.pane, cx));
                // Here, or (in no window found) answered by the first to look after a while.
                // The music: the same in every window, done by the first to look.
                let here = matches!(asked.ask, Ask::Music { .. }) || target.is_some_and(|id| tab_of(&self.tabs, id).is_some()) || at.elapsed() > Duration::from_secs(3);
                if here {
                    mine.push(queue.remove(k).0);
                } else {
                    k += 1;
                }
            }
            mine
        };
        for asked in mine {
            match self.do_ask(&asked, window, cx) {
                Ok(text) => crate::drive::answer(&asked, true, text),
                Err(text) => crate::drive::answer(&asked, false, text),
            }
        }
        self.type_waiting(cx);
    }

    /// Claude Code done, or waiting for an answer, in a pane out of sight: told.
    fn claude_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mine: Vec<(crate::claude::Event, usize)> = {
            let queue = cx.global::<Shared>().claude_events.clone();
            let Ok(mut queue) = queue.lock() else { return };
            // A pane closed meanwhile, or in no window: forgotten after a while.
            queue.retain(|(_, at)| at.elapsed() < Duration::from_secs(30));
            let mut mine = Vec::new();
            let tabs = &self.tabs;
            queue.retain(|(event, _)| {
                let tab = tabs.iter().position(|t| t.panes.values().any(|p| p.read(cx).term.token() == Some(event.pane.as_str())));
                tab.map(|i| mine.push((event.clone(), i))).is_none()
            });
            mine
        };
        if !self.config.settings.claude_notify {
            return;
        }
        let t = self.config.settings.language.strings();
        let focused = window.is_window_active();
        let style = self.config.settings.notify_style;
        for (event, i) in mine {
            let shown = i == self.active && self.settings_page.is_none();
            // In front of the user: nothing to tell.
            if shown && focused {
                continue;
            }
            let Some(tab) = self.tabs.get_mut(i) else { continue };
            let title = if event.waiting { t.claude_waiting } else { t.claude_done };
            if !shown {
                tab.done = Some((true, format!("{} {title}", if event.waiting { "…" } else { "✓" })));
            }
            let name = tab.title(cx);
            let body = match &event.message {
                Some(message) => format!("{message}\n{name}"),
                None => name,
            };
            let pane = tab.panes.iter().find(|(_, p)| p.read(cx).term.token() == Some(event.pane.as_str())).map(|(id, _)| *id);
            if !focused || style.system() {
                crate::notify::send(title, &body);
            }
            if !focused {
                crate::ui::attention::request(window);
            }
            self.notice(true, title.to_owned(), body, pane, focused && style.in_app());
        }
    }

    /// Lines for new panes, typed once their shell shows its prompt (given up after a minute).
    fn type_waiting(&mut self, cx: &mut Context<Self>) {
        let mut k = 0;
        while k < self.claude_typing.len() {
            let (id, ref text, since) = self.claude_typing[k];
            let Some(i) = tab_of(&self.tabs, id) else {
                self.claude_typing.remove(k);
                continue;
            };
            let local = self.tabs[i].ssh.is_none();
            let typed = match self.tabs[i].panes.get(&id) {
                Some(pane) if pane.read(cx).term.ready_for_commands(since.elapsed(), local) => {
                    let text = text.clone();
                    pane.update(cx, |p, _| p.term.type_text(&text));
                    true
                }
                _ => since.elapsed() > Duration::from_secs(60),
            };
            if typed {
                self.claude_typing.remove(k);
            } else {
                k += 1;
            }
        }
    }

    /// A tab opened behind the one shown, its shells started: its first pane.
    fn open_in_background(&mut self, state: &TabState, profile: Option<Uuid>, cx: &mut Context<Self>) -> PaneId {
        let active = self.active;
        self.open_tab(state, profile, cx);
        let index = self.tabs.len() - 1;
        self.active = active.min(index);
        self.start_pending(index, cx);
        self.tabs[index].layout.first_leaf()
    }

    /// The tab of pane `id` in this window: an error for Claude else.
    fn local_pane(&self, id: PaneId) -> Result<usize, String> {
        tab_of(&self.tabs, id).ok_or_else(|| format!("no pane {id} (see `ronnie panes`)"))
    }

    /// Text typed in pane `id` now, or once its shell started.
    fn type_in(&mut self, i: usize, id: PaneId, text: String, cx: &mut Context<Self>) {
        match self.tabs[i].panes.get(&id) {
            Some(pane) => pane.update(cx, |p, _| p.term.type_text(&text)),
            None => self.claude_typing.push((id, text, Instant::now())),
        }
    }

    fn do_ask(&mut self, asked: &Asked, window: &mut Window, cx: &mut Context<Self>) -> Result<String, String> {
        let me = self.pane_by_token(&asked.pane, cx);
        let t = self.config.settings.language.strings();
        let later = |what: &str| Err(format!("{what} isn't in this version of Ronnie's window yet"));
        match &asked.ask {
            Ask::Panes => Ok(self.panes_text(me, cx)),
            Ask::Open { .. } => later("the editor beside the terminals"),
            Ask::Run { command, cwd, down, name, into } => {
                // The pane split: the asking one, or the one named.
                let of = match into {
                    Some(pane) => *pane,
                    None => me.ok_or("the asking pane isn't in Ronnie anymore")?,
                };
                let i = tab_of(&self.tabs, of).ok_or_else(|| if into.is_some() { format!("no pane {of} in this window (see `ronnie panes`)") } else { "the asking pane isn't in this window".into() })?;
                let new = self.split_in(i, of, if *down { Direction::Down } else { Direction::Right }, cx).ok_or("the pane couldn't be made")?;
                if let Some(name) = name {
                    self.tabs[i].names.insert(new, name.clone());
                }
                let mut text = String::new();
                if let Some(cwd) = cwd {
                    text.push_str(&format!("cd {}\r", quoted(&cwd.display().to_string())));
                }
                text.push_str(&format!("{command}\r"));
                self.claude_typing.push((new, text, Instant::now()));
                let beside = if into.is_some() { format!("pane {of}") } else { "yours".into() };
                cx.notify();
                Ok(format!("Pane {new} made beside {beside}, running: {command}\nIts output: `ronnie output {new}`."))
            }
            Ask::Tab { cwd, command, name } => {
                let state = TabState { name: name.clone(), layout: Layout::Pane { cwd: cwd.clone(), history: None, name: None, startup: None, node: None }, ..Default::default() };
                let id = self.open_in_background(&state, None, cx);
                if let Some(command) = command {
                    self.claude_typing.push((id, format!("{command}\r"), Instant::now()));
                }
                let label = name.clone().or_else(|| cwd.as_ref().map(|c| c.display().to_string())).unwrap_or_default();
                self.claude_notice(t.claude_opened_tab, label, Lead::Pane(id));
                Ok(format!("Tab opened in the background, its pane: {id}. The user is told (and can go to it)."))
            }
            Ask::Type { pane, text } | Ask::Keys { pane, text } => {
                if me == Some(*pane) {
                    return Err("that's your own pane".into());
                }
                let i = self.local_pane(*pane)?;
                let typed = if matches!(asked.ask, Ask::Type { .. }) { format!("{text}\r") } else { text.clone() };
                self.type_in(i, *pane, typed, cx);
                Ok(if matches!(asked.ask, Ask::Type { .. }) { format!("Typed in pane {pane}.") } else { format!("Sent to pane {pane}.") })
            }
            Ask::Cd { pane, dir } => {
                if me == Some(*pane) {
                    return Err("that's your own pane".into());
                }
                let i = self.local_pane(*pane)?;
                self.type_in(i, *pane, format!("cd {}\r", quoted(&dir.display().to_string())), cx);
                if self.tabs[i].ssh.is_none() && !dir.is_dir() {
                    return Err(format!("{}: no such folder (typed anyway)", dir.display()));
                }
                Ok(format!("Pane {pane} goes to {}.", dir.display()))
            }
            Ask::Output { pane, lines } => {
                let i = self.local_pane(*pane)?;
                match self.tabs[i].panes.get(pane) {
                    Some(p) => p.read(cx).term.dump((*lines).clamp(1, 5000)).map(|b| crate::drive::plain(&b)).ok_or_else(|| "a full-screen program (vim, htop…) has that pane's screen".into()),
                    None => Err("that pane's shell hasn't started yet (its tab was never shown)".into()),
                }
            }
            Ask::Node { pane, version } => {
                let i = self.local_pane(*pane)?;
                if self.tabs[i].ssh.is_some() {
                    return Err("an SSH pane: Ronnie's Node.js versions are for local panes".into());
                }
                let version = version.as_ref().map(|v| if v.starts_with('v') { v.clone() } else { format!("v{v}") });
                if let Some(v) = &version
                    && !crate::node::is_installed(v)
                {
                    return Err(format!("{v} isn't installed ({})", installed_text()));
                }
                let tab = &mut self.tabs[i];
                match &version {
                    Some(v) => tab.nodes.insert(*pane, v.clone()),
                    None => tab.nodes.remove(pane),
                };
                if let Some(history) = tab.histories.get(pane) {
                    crate::node::set_pane(*history, version.as_deref());
                }
                cx.notify();
                Ok(format!("Pane {pane} uses {} from its next command.", version.as_deref().unwrap_or("the system's Node.js")))
            }
            Ask::NodeInstall { version } => {
                let v = if version.starts_with('v') { version.clone() } else { format!("v{version}") };
                if v.split('.').count() != 3 {
                    return Err("an exact version: vX.Y.Z".into());
                }
                if crate::node::is_installed(&v) {
                    return Ok(format!("{v} is installed already."));
                }
                let shared = cx.global_mut::<Shared>();
                let waker = shared.waker.clone();
                shared.dev.install_node(v.clone(), &waker);
                Ok(format!("Installing {v} (about a minute): `ronnie node` lists it once done."))
            }
            Ask::Projects => Ok(self.projects_text(cx)),
            Ask::ProjectNew { name, settings } => self.project_new_asked(name, settings, cx),
            Ask::ProjectSet { name, settings } => self.project_set_asked(name, settings, cx),
            Ask::ProjectStart { name } => self.project_start_asked(name, window, cx),
            Ask::ProjectStop { name } => self.project_stop_asked(name, cx),
            Ask::EnvInstall { kind, version } => {
                if crate::envs::is_installed(*kind, version) {
                    return Ok(format!("{} {version} is installed already.", kind.name()));
                }
                let shared = cx.global_mut::<Shared>();
                let waker = shared.waker.clone();
                shared.dev.install_env_version(*kind, version.clone(), &waker);
                Ok(format!("Installing {} {version} in the background (its page in Dev shows how far): `ronnie env` lists it once done.", kind.name()))
            }
            Ask::Rename { pane, name } => {
                let i = self.local_pane(*pane)?;
                match name {
                    Some(name) => self.tabs[i].names.insert(*pane, name.clone()),
                    None => self.tabs[i].names.remove(pane),
                };
                cx.notify();
                Ok(format!("Pane {pane} renamed."))
            }
            Ask::Close { pane } => {
                if me == Some(*pane) {
                    return Err("that's your own pane".into());
                }
                let i = self.local_pane(*pane)?;
                self.remove_pane(i, *pane, window, cx);
                Ok(format!("Pane {pane} closed."))
            }
            Ask::Show { what } => match what {
                View::Pane(id) => {
                    let i = tab_of(&self.tabs, *id).ok_or_else(|| format!("no pane {id}"))?;
                    let title = self.tabs[i].title(cx);
                    self.claude_notice(t.claude_suggests, title, Lead::Pane(*id));
                    Ok("Proposed to the user (a notice to accept).".into())
                }
                View::Notes => {
                    self.claude_notice(t.claude_suggests, t.notes.to_owned(), Lead::Notes);
                    Ok("Proposed to the user (a notice to accept).".into())
                }
                View::Note(prefix) => {
                    let (id, title) = cx.global::<Shared>().notes.find(prefix).ok_or_else(|| format!("no note {prefix}"))?;
                    self.claude_notice(t.claude_suggests, title, Lead::Note(id));
                    Ok("Proposed to the user (a notice to accept).".into())
                }
                View::Mails | View::Mail(_) => {
                    let id = if let View::Mail(id) = what { id.clone() } else { String::new() };
                    self.claude_notice(t.claude_suggests, t.mail_title.to_owned(), Lead::Mail(id));
                    Ok("Proposed to the user (a notice to accept).".into())
                }
                View::Dev => {
                    self.claude_notice(t.claude_suggests, t.cat_dev.to_owned(), Lead::Dev);
                    Ok("Proposed to the user (a notice to accept).".into())
                }
            },
            Ask::Profile(profile) => self.make_profile(profile, cx),
            Ask::Hosts => Ok(self.hosts_text()),
            Ask::Host(new) => self.make_host(new),
            Ask::Music { act } => self.music_ask(act, cx),
            Ask::OpenProfile { name } => {
                let profile = self.config.profiles.iter().find(|p| p.tab.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(name))).ok_or_else(|| format!("no profile {name}"))?;
                let (id, state) = (profile.id, profile.tab.clone());
                if let Some(pane) = self.tabs.iter().find(|t| t.profile == Some(id)).map(|t| t.layout.first_leaf()) {
                    return Ok(format!("Already open: its first pane is {pane}."));
                }
                let pane = self.open_in_background(&state, Some(id), cx);
                self.claude_notice(t.claude_opened_tab, name.clone(), Lead::Pane(pane));
                Ok(format!("Opened in the background, its first pane: {pane}. The user is told."))
            }
        }
    }

    fn make_profile(&mut self, new: &NewProfile, cx: &mut Context<Self>) -> Result<String, String> {
        let color = color(&new.color)?;
        let named = self.config.profiles.iter().position(|p| p.tab.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&new.name)));
        if new.replace && named.is_none() {
            return Err(format!("no profile {} to replace (see `ronnie panes`)", new.name));
        }
        if !new.replace {
            if named.is_some() {
                return Err(format!("a profile named {0} exists already: open it (`ronnie profile open {0}`), or send it again with \"replace\": true to change it", new.name));
            }
            // The same project saved under another name: that one, not a second.
            for p in &self.config.profiles {
                let mut dirs = Vec::new();
                layout_panes(&p.tab.layout, &mut dirs);
                if let Some(dir) = new.panes.iter().map(|n| &n.cwd).find(|c| dirs.iter().flatten().any(|d| d == *c)) {
                    let name = p.name("?");
                    return Err(format!("the profile \"{name}\" has {} already: open it (`ronnie profile open \"{name}\"`), or send it with \"name\": \"{name}\" and \"replace\": true to change it", dir.display()));
                }
            }
        }
        for pane in &new.panes {
            if !pane.cwd.is_dir() {
                return Err(format!("{}: no such folder", pane.cwd.display()));
            }
            if let Some(v) = &pane.node
                && !crate::node::is_installed(v)
            {
                return Err(format!("Node.js {v} isn't installed ({})", installed_text()));
            }
        }
        let panes = new.panes.iter().map(|p| Layout::Pane { cwd: Some(p.cwd.clone()), history: None, name: p.name.clone(), startup: p.startup.clone(), node: p.node.clone() }).collect();
        let layout = row_of(panes, if new.down { Axis::Vertical } else { Axis::Horizontal });
        let t = self.config.settings.language.strings();
        if let Some(k) = named.filter(|_| new.replace) {
            // Changed in place: its id (tabs opened from it, its commands) and its name as it was written.
            let profile = &mut self.config.profiles[k];
            profile.tab.layout = layout;
            if color.is_some() {
                profile.tab.color = color;
            }
            let (id, name) = (profile.id, profile.name("?").to_owned());
            if new.open {
                let state = profile.tab.clone();
                let pane = self.open_in_background(&state, Some(id), cx);
                self.claude_notice(t.claude_made_profile, name.clone(), Lead::Pane(pane));
                return Ok(format!("Profile {name} changed and opened in the background, its first pane: {pane}. The user is told."));
            }
            self.claude_notice(t.claude_made_profile, name.clone(), Lead::Item(id));
            return Ok(format!("Profile {name} changed (a tab already open from it keeps its panes until reopened). The user is told."));
        }
        let state = TabState { name: Some(new.name.clone()), color, layout, ..Default::default() };
        let id = Uuid::new_v4();
        self.config.profiles.push(Profile { id, tab: state.clone(), commands: Vec::new(), extra: Default::default() });
        if new.open {
            let pane = self.open_in_background(&state, Some(id), cx);
            self.claude_notice(t.claude_made_profile, new.name.clone(), Lead::Pane(pane));
            return Ok(format!("Profile {} saved and opened in the background, its first pane: {pane}. The user is told.", new.name));
        }
        self.claude_notice(t.claude_made_profile, new.name.clone(), Lead::Item(id));
        Ok(format!("Profile {} saved (in the left column). The user is told.", new.name))
    }

    /// The SSH servers saved, for Claude: name, address, login, group (never a password).
    fn hosts_text(&self) -> String {
        if self.config.ssh.is_empty() {
            return "No SSH server saved.".into();
        }
        let mut out = String::new();
        for h in &self.config.ssh {
            let auth = match h.auth_method() {
                crate::ssh::SshAuth::Auto => "ssh's defaults".to_owned(),
                crate::ssh::SshAuth::Key => format!("key {}", h.identity_file.as_ref().map_or("(ssh's)".into(), |p| p.display().to_string())),
                crate::ssh::SshAuth::Password => if h.password_saved { "password saved in Ronnie".into() } else { "password (not saved yet)".into() },
                crate::ssh::SshAuth::Ask => "password typed each time".into(),
                crate::ssh::SshAuth::Interactive => "the server's questions".into(),
            };
            let group = self.config.groups.iter().find(|g| g.items.contains(&h.id)).map(|g| format!(", group \"{}\"", g.name)).unwrap_or_default();
            let jump = h.jump.as_ref().map(|j| format!(", through {j}")).unwrap_or_default();
            out.push_str(&format!("\"{}\" {} ({auth}{jump}{group})\n", h.name, h.address()));
        }
        out
    }

    /// An SSH server saved from `ronnie ssh add`.
    fn make_host(&mut self, new: &crate::drive::NewHost) -> Result<String, String> {
        use crate::ssh::{SshAuth, SshHost};
        let name = new.name.trim();
        if name.is_empty() || new.host.trim().is_empty() || new.host.contains(char::is_whitespace) {
            return Err("a server needs a name and an address (without spaces)".into());
        }
        if self.config.ssh.iter().any(|h| h.name.eq_ignore_ascii_case(name)) {
            return Err(format!("an SSH server named {name} exists already"));
        }
        let auth = match new.auth.as_deref() {
            None => {
                if new.key.is_some() {
                    SshAuth::Key
                } else {
                    SshAuth::Auto
                }
            }
            Some("auto") => SshAuth::Auto,
            Some("key") => SshAuth::Key,
            Some("password") => SshAuth::Password,
            Some("ask") => SshAuth::Ask,
            Some("interactive") => SshAuth::Interactive,
            Some(other) => return Err(format!("{other}: --auth is auto, key, password, ask or interactive")),
        };
        if let Some(key) = &new.key
            && !key.is_file()
        {
            return Err(format!("{}: no such key file", key.display()));
        }
        let host = SshHost {
            name: name.to_owned(),
            host: new.host.trim().to_owned(),
            user: new.user.clone(),
            port: new.port.filter(|p| *p != 22),
            auth: Some(auth),
            identity_file: new.key.clone(),
            jump: new.jump.clone().filter(|j| !j.trim().is_empty()),
            start_dir: new.dir.clone().filter(|d| !d.trim().is_empty()),
            color: color(&new.color)?,
            ..SshHost::new()
        };
        let id = host.id;
        self.config.ssh.push(host);
        // In its group (made at the top of the SSH section if there is none of that name).
        match new.group.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
            Some(g) => match self.config.groups.iter_mut().find(|x| !x.local && !x.db && x.name.eq_ignore_ascii_case(g)) {
                Some(x) => x.items.push(id),
                None => self.config.groups.push(crate::config::Group { id: Uuid::new_v4(), name: g.to_owned(), collapsed: false, items: vec![id], local: false, db: false, parent: None, extra: Default::default() }),
            },
            None => self.config.ungrouped.push(id),
        }
        let t = self.config.settings.language.strings();
        self.claude_notice(t.claude_made_host, name.to_owned(), Lead::Item(id));
        let more = if auth == SshAuth::Password { " Its password isn't saved: the user types it in the server's settings (right click › Edit), or at the first connection." } else { "" };
        Ok(format!("SSH server {name} saved (left column, SSH servers). The user is told; a click on the notice connects.{more}"))
    }

    /// This window's tabs and panes, as Claude is told them.
    pub(super) fn tabs_text(&self, me: Option<PaneId>, open_profiles: &mut Vec<Uuid>, cx: &gpui::App) -> String {
        let mut out = String::new();
        for (i, tab) in self.tabs.iter().enumerate() {
            let mut line = format!("  Tab \"{}\"", tab.title(cx));
            if let Some(p) = tab.profile.and_then(|id| self.config.profiles.iter().find(|p| p.id == id)) {
                open_profiles.push(p.id);
                line.push_str(&format!(", profile \"{}\"", p.name("?")));
            }
            if let Some(host) = tab.ssh.and_then(|id| self.config.ssh.iter().find(|h| h.id == id)) {
                line.push_str(&format!(", SSH {}", host.name));
            }
            if tab.db.is_some() {
                line.push_str(", database");
            }
            if i == self.active {
                line.push_str(" [shown]");
            }
            out.push_str(&line);
            out.push('\n');
            for id in tab.layout.leaves() {
                out.push_str(&pane_line(tab, id, me, cx));
                out.push('\n');
            }
        }
        out
    }

    /// What Claude is told of the windows, tabs, panes and profiles.
    fn panes_text(&self, me: Option<PaneId>, cx: &gpui::App) -> String {
        let mut open_profiles = Vec::new();
        let mut out = format!("Window 1 (yours)\n{}", self.tabs_text(me, &mut open_profiles, cx));
        // The other windows (this one, being updated, doesn't read itself).
        let mut n = 1;
        for handle in cx.windows().into_iter().filter_map(|w| w.downcast::<Shell>()) {
            if let Ok(shell) = handle.read(cx) {
                n += 1;
                out.push_str(&format!("Window {n}\n{}", shell.tabs_text(None, &mut open_profiles, cx)));
            }
        }
        let saved: Vec<String> = self
            .config
            .profiles
            .iter()
            .map(|p| {
                let mut dirs = Vec::new();
                layout_panes(&p.tab.layout, &mut dirs);
                let dirs: Vec<String> = dirs.iter().map(|d| d.as_deref().map_or_else(|| "~".into(), |d| d.display().to_string())).collect();
                format!("  \"{}\"{}: {}", p.name("?"), if open_profiles.contains(&p.id) { " (open)" } else { "" }, dirs.join(", "))
            })
            .collect();
        if !saved.is_empty() {
            out.push_str(&format!("Saved profiles:\n{}\n", saved.join("\n")));
        }
        let node = crate::node::installed();
        out.push_str(&format!("Node.js installed in Ronnie: {}", if node.is_empty() { "none".into() } else { node.join(", ") }));
        out
    }
}

fn pane_line(tab: &Tab, id: PaneId, me: Option<PaneId>, cx: &gpui::App) -> String {
    let mut line = format!("    pane {id}");
    if let Some(name) = tab.names.get(&id) {
        line.push_str(&format!(" \"{name}\""));
    }
    let term = tab.panes.get(&id).map(|p| &p.read(cx).term);
    let cwd = match tab.ssh {
        Some(_) => term.and_then(|t| t.reported_cwd()).map(PathBuf::from),
        None => term.and_then(|t| t.cwd()).or_else(|| tab.cwds.get(&id).cloned()),
    };
    if let Some(cwd) = cwd {
        line.push_str(&format!(": {}", cwd.display()));
    }
    match term {
        None => line.push_str(" (not started: its tab was never shown)"),
        Some(term) if term.has_exited() => line.push_str(" (ended)"),
        Some(term) => {
            if let Some(program) = term.foreground() {
                line.push_str(&format!(", running {program}"));
            }
        }
    }
    if let Some(node) = tab.nodes.get(&id) {
        line.push_str(&format!(", Node.js {node}"));
    }
    if tab.focused == id {
        line.push_str(" [focused]");
    }
    if me == Some(id) {
        line.push_str("  <- you");
    }
    line
}
