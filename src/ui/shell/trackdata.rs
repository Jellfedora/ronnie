//! The tracking's data, shared by the windows (`Shared::track`): the projects listed and read, the calls
//! going on (each in a thread, its answer by a channel read at each frame), the images the descriptions
//! show, the conversations with Claude. As egui's (app/track.rs): see trackpage.rs for the page.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use uuid::Uuid;

use super::trackpage::{Import, Section, Tab};
use super::{Page, Shared, Shell};
use crate::config::Category;
use crate::track::{self, Client, Project, Summary};

/// Read again this often while the page is shown (Claude may have written, with `ronnie track`).
const REFRESH: Duration = Duration::from_secs(20);
/// And this often otherwise (the island shows the hours left).
const IDLE_REFRESH: Duration = Duration::from_secs(300);

/// What a call gave back.
pub(super) enum Done {
    List(Result<Vec<Summary>, String>),
    /// A project read, or written (then shown, when `select`).
    Project { result: Box<Result<Project, String>>, select: bool },
    /// A project gone (deleted, or left): its id.
    Gone(Result<String, String>),
    /// Projects made from profiles: each one and its profile.
    Made(Vec<(Result<Project, String>, Option<Uuid>)>),
    /// An image of a description read (`track-files/<id>`).
    Image { src: String, result: Result<Vec<u8>, String> },
    /// A joined file opened (downloaded, then given to the system), or not.
    Opened(Result<(), String>),
}

pub struct TrackData {
    tx: Sender<Done>,
    rx: Receiver<Done>,
    pub(super) list: Option<Result<Vec<Summary>, String>>,
    pub(super) projects: HashMap<String, Project>,
    /// Calls going on.
    pub(super) busy: usize,
    fetched_at: Option<Instant>,
    pub(super) show_archived: bool,
    /// The profiles proposed once already (with no project yet).
    offered: bool,
    /// The images the descriptions show, read (or just pasted), and those being read.
    pub(super) images: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    asked: HashSet<String>,
    /// The conversations with Claude, by project (see trackchat.rs).
    pub(super) chat: super::trackchat::ChatData,
}

impl Default for TrackData {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self { tx, rx, list: None, projects: HashMap::new(), busy: 0, fetched_at: None, show_archived: false, offered: false, images: Arc::new(Mutex::new(HashMap::new())), asked: HashSet::new(), chat: Default::default() }
    }
}

impl TrackData {
    /// A call, in a thread; its answer comes back by the channel.
    fn spawn(&mut self, waker: &crate::waker::Waker, call: impl FnOnce(&Client) -> Done + Send + 'static) {
        let Ok(client) = Client::local() else { return };
        self.busy += 1;
        let (tx, waker) = (self.tx.clone(), waker.clone());
        let _ = std::thread::Builder::new().name("track".into()).spawn(move || {
            let _ = tx.send(call(&client));
            waker.request_repaint();
        });
    }

    /// The projects listed, sorted by client then name (the archived ones only when asked).
    pub(super) fn shown(&self) -> Vec<Summary> {
        match &self.list {
            Some(Ok(list)) => list.iter().filter(|p| self.show_archived || p.archived.is_none()).cloned().collect(),
            _ => Vec::new(),
        }
    }

    /// The clients already named, for the new projects.
    pub(super) fn clients(&self) -> Vec<String> {
        let mut set = BTreeSet::new();
        if let Some(Ok(list)) = &self.list {
            for p in list {
                if let Some(c) = &p.client {
                    set.insert(c.clone());
                }
            }
        }
        set.into_iter().collect()
    }
}

fn data(cx: &mut gpui::App) -> (&mut TrackData, crate::waker::Waker) {
    let shared = cx.global_mut::<Shared>();
    let waker = shared.waker.clone();
    (&mut shared.track, waker)
}

/// A call made with the shared data.
pub(super) fn spawn(cx: &mut gpui::App, call: impl FnOnce(&Client) -> Done + Send + 'static) {
    let (d, waker) = data(cx);
    d.spawn(&waker, call);
}

fn sort(list: &mut [Summary]) {
    list.sort_by_key(|s| (s.client.clone().unwrap_or_default().to_lowercase(), s.name.to_lowercase()));
}

impl Shell {
    /// The list (and the projects changed since) read.
    pub(super) fn track_refresh(&mut self, cx: &mut Context<Self>) {
        let (d, waker) = data(cx);
        d.fetched_at = Some(Instant::now());
        d.spawn(&waker, |c| Done::List(c.projects()));
    }

    pub(super) fn track_fetch(&mut self, id: &str, select: bool, cx: &mut Context<Self>) {
        let id = id.to_owned();
        spawn(cx, move |c| Done::Project { result: Box::new(c.project(&id)), select });
    }

    /// A write; the project as it is then comes back.
    pub(super) fn track_write(&mut self, cx: &mut Context<Self>, call: impl FnOnce(&Client) -> Result<Project, String> + Send + 'static) {
        spawn(cx, move |c| Done::Project { result: Box::new(call(c)), select: false });
    }

    /// The images `text` shows (`track-files/<id>`) not read yet, read.
    pub(super) fn track_want_images(&mut self, project: &str, text: &str, cx: &mut Context<Self>) {
        let wanted: Vec<String> = crate::notes::md::image_sources(text).into_iter().filter(|s| s.starts_with(track::FILES_PREFIX)).map(str::to_owned).collect();
        for src in wanted {
            let (d, waker) = data(cx);
            if d.images.lock().is_ok_and(|m| m.contains_key(&src)) || !d.asked.insert(src.clone()) {
                continue;
            }
            let (project, file) = (project.to_owned(), src[track::FILES_PREFIX.len()..].to_owned());
            d.spawn(&waker, move |c| Done::Image { result: c.download(&project, &file), src });
        }
    }

    /// An image just pasted in a description: shown at once, kept joined to `on`.
    pub(super) fn track_pasted(&mut self, project: &str, on: &str, file: String, png: Vec<u8>, cx: &mut Context<Self>) {
        let src = format!("{}{file}", track::FILES_PREFIX);
        if let Ok(mut m) = cx.global::<Shared>().track.images.lock() {
            m.insert(src, png.clone());
        }
        self.track_send_file(project, on, file, "image.png".to_owned(), png, cx);
    }

    /// A file kept, joined to `on` (`project`, `task:<id>`...), under the id `file`.
    fn track_send_file(&mut self, project: &str, on: &str, file: String, name: String, bytes: Vec<u8>, cx: &mut Context<Self>) {
        let (id, on) = (project.to_owned(), on.to_owned());
        self.track_write(cx, move |c| {
            c.upload(&id, &on, &file, &name, &bytes)?;
            c.project(&id)
        });
    }

    /// Files picked or dropped, sent joined to `on`; too big ones said. The ids given them.
    pub(super) fn track_attach(&mut self, project: &str, on: &str, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) -> Vec<String> {
        let t = self.config.settings.language.strings();
        let mut sent = Vec::new();
        for path in paths {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "fichier".into());
            match std::fs::metadata(&path) {
                Ok(m) if m.len() > track::FILE_MAX => {
                    self.errors.push(t.track_file_too_big.replace("{file}", &name));
                    continue;
                }
                Ok(m) if m.is_dir() => continue,
                Err(e) => {
                    self.errors.push(format!("{name} : {e}"));
                    continue;
                }
                Ok(_) => {}
            }
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let file = Uuid::new_v4().to_string();
                    sent.push(file.clone());
                    self.track_send_file(project, on, file, name, bytes, cx);
                }
                Err(e) => self.errors.push(format!("{name} : {e}")),
            }
        }
        sent
    }

    /// A joined file opened: downloaded in a folder of Ronnie's, then given to the system.
    pub(super) fn track_open_file(&mut self, project: &str, file: &track::TrackFile, cx: &mut Context<Self>) {
        let (project, id, name) = (project.to_owned(), file.id.clone(), file.name.clone());
        spawn(cx, move |c| {
            Done::Opened((|| {
                let bytes = c.download(&project, &id)?;
                let dir = std::env::temp_dir().join("ronnie-track").join(&id);
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                // Its name, never a path.
                let safe: String = name.chars().map(|ch| if matches!(ch, '/' | '\\' | ':') || ch.is_control() { '_' } else { ch }).collect();
                let path = dir.join(if safe.trim_matches('.').is_empty() { "fichier".to_owned() } else { safe });
                std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
                crate::terminal::links::open(&path.to_string_lossy());
                Ok(())
            })())
        });
    }

    pub(super) fn track_delete_file(&mut self, project: &str, file: &str, cx: &mut Context<Self>) {
        let (id, file) = (project.to_owned(), file.to_owned());
        self.track_write(cx, move |c| {
            c.delete_file(&id, &file)?;
            c.project(&id)
        });
    }

    /// Collects what the calls answered; asks again now and then.
    pub(super) fn track_poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.track_chat_poll(cx);
        let t = self.config.settings.language.strings();
        let page = self.page == Some(Page::Track);
        let mut changed = false;
        let (mut fetch, mut import) = (Vec::new(), false);
        loop {
            let done = match cx.global::<Shared>().track.rx.try_recv() {
                Ok(d) => d,
                Err(_) => break,
            };
            changed = true;
            let d = &mut cx.global_mut::<Shared>().track;
            d.busy = d.busy.saturating_sub(1);
            match done {
                Done::List(Ok(list)) => {
                    // The projects changed since (or never read) read again; those gone forgotten.
                    let stale: Vec<String> = list.iter().filter(|s| d.projects.get(&s.id).is_none_or(|p| p.updated != s.updated || p.role != s.role)).map(|s| s.id.clone()).collect();
                    d.projects.retain(|id, _| list.iter().any(|s| &s.id == id));
                    if self.config.settings.track_selected.as_ref().is_some_and(|id| !list.iter().any(|s| &s.id == id)) {
                        self.config.settings.track_selected = None;
                    }
                    // Profiles tied to projects that are no more (those of the old shared Suivi on
                    // floor): free again, so « Reprendre des profils » offers them.
                    self.config.settings.track_profiles.retain(|id, _| list.iter().any(|s| &s.id == id));
                    let first = list.is_empty() && !d.offered && page;
                    d.list = Some(Ok(list));
                    if first && !self.config.profiles.is_empty() {
                        d.offered = true;
                    }
                    fetch.extend(stale);
                    // No project yet: the profiles proposed, once.
                    import |= first && !self.config.profiles.is_empty();
                }
                Done::List(Err(e)) => {
                    if !matches!(d.list, Some(Ok(_))) {
                        d.list = Some(Err(e));
                    }
                }
                Done::Project { result, select } => match *result {
                    Err(e) => self.errors.push(format!("{} : {e}", t.track_failed)),
                    Ok(project) => {
                        if let Some(Ok(list)) = &mut d.list {
                            let summary = project.summary();
                            match list.iter_mut().find(|s| s.id == summary.id) {
                                Some(s) => *s = summary,
                                None => list.push(summary),
                            }
                            sort(list);
                        }
                        let id = project.id.clone();
                        d.projects.insert(id.clone(), project);
                        if select {
                            self.config.settings.track_selected = Some(id);
                            if let Some(ui) = self.track_ui.as_mut() {
                                ui.tab = Tab::Overview;
                            }
                        }
                    }
                },
                Done::Gone(Ok(id)) => {
                    d.projects.remove(&id);
                    if let Some(Ok(list)) = &mut d.list {
                        list.retain(|s| s.id != id);
                    }
                    self.config.settings.track_profiles.remove(&id);
                    if self.config.settings.track_selected.as_deref() == Some(id.as_str()) {
                        self.config.settings.track_selected = None;
                    }
                }
                Done::Gone(Err(e)) => self.errors.push(format!("{} : {e}", t.track_failed)),
                Done::Image { src, result } => {
                    d.asked.remove(&src);
                    if let Ok(mut m) = d.images.lock() {
                        m.insert(src, result.unwrap_or_default());
                    }
                }
                Done::Opened(Ok(())) => {}
                Done::Opened(Err(e)) => self.errors.push(format!("{} : {e}", t.track_failed)),
                Done::Made(made) => {
                    let mut errors = Vec::new();
                    for (result, profile) in made {
                        match result {
                            Ok(project) => {
                                if let Some(profile) = profile {
                                    self.config.settings.track_profiles.insert(project.id.clone(), profile);
                                }
                                if let Some(Ok(list)) = &mut d.list {
                                    list.push(project.summary());
                                    sort(list);
                                }
                                self.config.settings.track_selected = Some(project.id.clone());
                                d.projects.insert(project.id.clone(), project);
                            }
                            Err(e) => errors.push(e),
                        }
                    }
                    if !errors.is_empty() {
                        self.errors.push(format!("{} : {}", t.track_failed, errors.join(" ; ")));
                    }
                }
            }
        }
        for id in fetch {
            self.track_fetch(&id, false, cx);
        }
        if import {
            self.track_import_open(cx);
        }
        if changed {
            cx.refresh_windows();
        }
        // Asked again: often while shown, now and then otherwise (the island's hours left).
        let shared = cx.global::<Shared>();
        if !self.config.settings.hidden_categories.contains(&Category::Track) && !shared.read_only && Client::local().is_ok() {
            let every = if page { REFRESH } else { IDLE_REFRESH };
            let d = &shared.track;
            if d.busy == 0 && d.fetched_at.is_none_or(|at| at.elapsed() > every) {
                self.track_refresh(cx);
            }
            cx.global::<Shared>().waker.request_repaint_after(every);
        }
        let _ = window;
    }

    /// The profiles proposed to become projects (those not tied to one already).
    pub(super) fn track_import_open(&mut self, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let tied: Vec<Uuid> = self.config.settings.track_profiles.values().copied().collect();
        // The client is often the profile itself: its name, to change.
        let rows: Vec<(Uuid, bool, String, String)> = self.config.profiles.iter().filter(|p| !tied.contains(&p.id)).map(|p| (p.id, false, p.name(t.untitled).to_owned(), p.name(t.untitled).to_owned())).collect();
        if rows.is_empty() {
            self.errors.push(t.track_import_none.to_owned());
            return;
        }
        // The local groups, each followed by its sub-groups; then the profiles in none.
        let groups: Vec<&crate::config::Group> = self.config.groups.iter().filter(|g| g.local).collect();
        let row_of = |id: &Uuid| rows.iter().position(|r| r.0 == *id);
        let mut sections = Vec::new();
        fn walk(groups: &[&crate::config::Group], parent: Option<Uuid>, depth: usize, row_of: &dyn Fn(&Uuid) -> Option<usize>, sections: &mut Vec<Section>) -> Vec<usize> {
            let mut under = Vec::new();
            for g in groups.iter().filter(|g| g.parent == parent) {
                let at = sections.len();
                let own: Vec<usize> = g.items.iter().filter_map(row_of).collect();
                sections.push(Section { name: Some(g.name.clone()), depth, own: own.clone(), all: Vec::new() });
                let mut all = own;
                // Guarded against a group its own ancestor (a broken config).
                if depth < 8 {
                    all.extend(walk(groups, Some(g.id), depth + 1, row_of, sections));
                }
                sections[at].all = all.clone();
                under.extend(all);
            }
            under
        }
        let grouped = walk(&groups, None, 0, &row_of, &mut sections);
        // Empty groups (all their profiles tied already) left out.
        sections.retain(|s| !s.all.is_empty());
        let rest: Vec<usize> = (0..rows.len()).filter(|k| !grouped.contains(k)).collect();
        if !rest.is_empty() {
            sections.push(Section { name: None, depth: 0, own: rest.clone(), all: rest });
        }
        self.ensure_track_ui(cx);
        if let Some(ui) = self.track_ui.as_mut() {
            ui.form = Some(super::trackforms::Form::Import(Import { rows, sections }));
        }
        cx.notify();
    }
}
