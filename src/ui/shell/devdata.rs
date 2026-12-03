//! The Dev page's data, shared by the windows (`Shared::dev`): the Node.js versions installed and
//! published (installs in threads), the projects' environments (PHP, nginx, MySQL, MariaDB) likewise,
//! and the mail catcher's server and its mails. As egui's (app/dev.rs, app/envs.rs, app/mail.rs); see
//! devpage.rs and mailpage.rs for the pages.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::envs::{self, Kind as Env};
use crate::node::{self, Progress};
use crate::waker::Waker;

/// The versions published, once fetched (or why they couldn't be).
type Fetched<R> = Result<Vec<R>, String>;
type Slot<T> = Arc<Mutex<Option<T>>>;

pub(super) struct Install {
    pub(super) kind: Option<Env>,
    pub(super) version: String,
    pub(super) progress: Arc<Mutex<Progress>>,
    result: Slot<Result<(), String>>,
}

pub struct DevData {
    /// Node.js: the versions installed, the newest first.
    pub(super) node_installed: Vec<String>,
    pub(super) node_releases: Option<Fetched<node::Release>>,
    node_fetching: Option<Slot<Fetched<node::Release>>>,
    /// The environments.
    pub(super) env_installed: HashMap<Env, Vec<String>>,
    pub(super) env_releases: HashMap<Env, Fetched<envs::Release>>,
    env_fetching: HashMap<Env, Slot<Fetched<envs::Release>>>,
    /// Node.js's (no kind) and the environments' installs under way.
    pub(super) installs: Vec<Install>,
    /// The mail catcher: its mails, its server, why it isn't listening.
    pub(super) mail_store: crate::mailbox::Shared,
    pub(super) mail_server: Option<crate::mailbox::Server>,
    pub(super) mail_error: Option<String>,
    /// Left running last time: started once, with the first window.
    pub(super) mail_started: bool,
}

impl Default for DevData {
    fn default() -> Self {
        let mut d = Self {
            node_installed: node::installed(),
            node_releases: None,
            node_fetching: None,
            env_installed: HashMap::new(),
            env_releases: HashMap::new(),
            env_fetching: HashMap::new(),
            installs: Vec::new(),
            mail_store: crate::mailbox::Store::load(),
            mail_server: None,
            mail_error: None,
            mail_started: false,
        };
        d.refresh();
        d
    }
}

impl DevData {
    /// The installed versions read again (one may have been added or removed elsewhere).
    pub(super) fn refresh(&mut self) {
        self.node_installed = node::installed();
        for kind in Env::ALL {
            self.env_installed.insert(kind, envs::installed(kind));
        }
    }

    pub(super) fn env_installed(&self, kind: Env) -> &[String] {
        self.env_installed.get(&kind).map(Vec::as_slice).unwrap_or_default()
    }

    pub(super) fn installing(&self, kind: Option<Env>, version: &str) -> Option<Progress> {
        self.installs.iter().find(|i| i.kind == kind && i.version == version).map(|i| *i.progress.lock().unwrap())
    }

    pub(super) fn node_fetching(&self) -> bool {
        self.node_fetching.is_some()
    }

    /// The Node.js versions published, asked for.
    pub(super) fn fetch_node(&mut self, waker: &Waker) {
        let slot: Slot<_> = Arc::default();
        self.node_fetching = Some(slot.clone());
        self.node_releases = None;
        let waker = waker.clone();
        let _ = std::thread::Builder::new().name("node-releases".into()).spawn(move || {
            *slot.lock().unwrap() = Some(node::releases().map_err(|e| format!("{e:#}")));
            waker.request_repaint();
        });
    }

    /// An environment's versions published, asked for unless they are or are being.
    pub(super) fn fetch_env_if_needed(&mut self, kind: Env, waker: &Waker) {
        if self.env_fetching.contains_key(&kind) || self.env_releases.get(&kind).is_some_and(Result::is_ok) {
            return;
        }
        self.fetch_env(kind, waker);
    }

    pub(super) fn fetch_env(&mut self, kind: Env, waker: &Waker) {
        let slot: Slot<_> = Arc::default();
        self.env_fetching.insert(kind, slot.clone());
        self.env_releases.remove(&kind);
        let waker = waker.clone();
        let _ = std::thread::Builder::new().name("env-releases".into()).spawn(move || {
            *slot.lock().unwrap() = Some(envs::releases(kind).map_err(|e| format!("{e:#}")));
            waker.request_repaint();
        });
    }

    fn start(&mut self, kind: Option<Env>, version: String, waker: &Waker, job: impl FnOnce(&Arc<Mutex<Progress>>, &Waker) -> anyhow::Result<()> + Send + 'static) {
        if self.installing(kind, &version).is_some() {
            return;
        }
        let progress = Arc::new(Mutex::new(Progress::default()));
        let result: Slot<_> = Arc::default();
        let (p, r, w, v) = (progress.clone(), result.clone(), waker.clone(), version.clone());
        let name = kind.map_or("Node.js", Env::name);
        let _ = std::thread::Builder::new().name("dev-install".into()).spawn(move || {
            let done = job(&p, &w).map_err(|e| format!("{e:#}"));
            crate::log::info(&match &done {
                Ok(()) => format!("{name} {v} installed"),
                Err(e) => format!("{name} {v} not installed: {e}"),
            });
            *r.lock().unwrap() = Some(done);
            w.request_repaint();
        });
        self.installs.push(Install { kind, version, progress, result });
    }

    pub(super) fn install_node(&mut self, version: String, waker: &Waker) {
        let v = version.clone();
        self.start(None, version, waker, move |p, w| node::install(&v, p, w));
    }

    pub(super) fn install_env(&mut self, kind: Env, release: envs::Release, waker: &Waker) {
        self.start(Some(kind), release.version.clone(), waker, move |p, w| envs::install(kind, &release, p, w));
    }

    /// `version` of `kind` installed, found first among those published (Claude's `ronnie env install`).
    pub(super) fn install_env_version(&mut self, kind: Env, version: String, waker: &Waker) {
        let v = version.clone();
        self.start(Some(kind), version, waker, move |p, w| {
            let release = envs::releases(kind)?.into_iter().find(|r| r.version == v).ok_or_else(|| anyhow::anyhow!("{} {v} isn't published anymore", kind.name()))?;
            envs::install(kind, &release, p, w)
        });
    }

    /// What finished in the background: the lists, the installs (their failures given back).
    pub(super) fn poll(&mut self) -> (bool, Vec<(Option<Env>, String, String)>) {
        let mut changed = false;
        if let Some(fetched) = self.node_fetching.as_ref().and_then(|f| f.lock().unwrap().take()) {
            self.node_releases = Some(fetched);
            self.node_fetching = None;
            changed = true;
        }
        let done: Vec<(Env, Fetched<envs::Release>)> = self.env_fetching.iter().filter_map(|(k, slot)| slot.lock().unwrap().take().map(|f| (*k, f))).collect();
        for (kind, fetched) in done {
            self.env_fetching.remove(&kind);
            self.env_releases.insert(kind, fetched);
            changed = true;
        }
        let mut failed = Vec::new();
        let mut installed = false;
        for install in std::mem::take(&mut self.installs) {
            let done = install.result.lock().unwrap().take();
            match done {
                None => self.installs.push(install),
                Some(Ok(())) => installed = true,
                Some(Err(e)) => failed.push((install.kind, install.version, e)),
            }
        }
        if installed {
            self.refresh();
        }
        (changed || installed || !failed.is_empty() || !self.installs.is_empty(), failed)
    }

    pub(super) fn mail_running(&self) -> Option<u16> {
        self.mail_server.as_ref().map(|s| s.port)
    }

    pub(super) fn mail_unread(&self) -> usize {
        self.mail_store.lock().unwrap().unread()
    }

    pub(super) fn mail_start(&mut self, port: u16, waker: &Waker) -> bool {
        match crate::mailbox::start(port, self.mail_store.clone(), waker.clone()) {
            Ok(server) => {
                self.mail_server = Some(server);
                self.mail_error = None;
                true
            }
            Err(e) => {
                self.mail_error = Some(format!("{e:#}"));
                false
            }
        }
    }
}
