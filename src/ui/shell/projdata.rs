//! The PHP projects' data, shared by the windows (`Shared::projects`): what runs them (`Stack`), their
//! starts and stops in the background, the projects copied in or made (WordPress), Xdebug downloaded,
//! the database servers started by hand, and the databases brought in (Local's sites, a .sql file,
//! WAMP's). As egui's (app/projects.rs, app/xdebug.rs, app/imports.rs, app/wamp.rs); each window
//! collects what ended (`poll`) and acts on it (projpage.rs).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use uuid::Uuid;

use crate::dbview::LocalServer;
use crate::envs::{self, Kind as Env, Progress};
use crate::i18n::Strings;
use crate::projects::{self, Db, LocalSite, Stack, Start, WampData};
use crate::waker::Waker;

type Slot<T> = Arc<Mutex<Option<T>>>;
/// A start's or a server's end: the port of its database server.
type Started = Slot<Result<Option<u16>, String>>;

/// The folder of the projects is read again so often (a folder added in it shows up).
pub(super) const SCAN_EVERY: Duration = Duration::from_secs(3);

/// A project being copied into the folder of the projects.
pub(super) struct Importing {
    pub(super) name: String,
    pub(super) copied: Arc<projects::Copied>,
    done: Slot<Result<PathBuf, String>>,
    pub(super) eta: crate::eta::Eta,
}

/// A new WordPress being made: its name, PHP version and database server.
pub(super) struct Creating {
    pub(super) name: String,
    php: Option<String>,
    db: Db,
    done: Slot<Result<PathBuf, String>>,
}

/// Xdebug being downloaded for a project's PHP version.
pub(super) struct XdebugJob {
    pub(super) id: Uuid,
    php: String,
    pub(super) progress: Arc<Mutex<Progress>>,
    done: Slot<Result<(), String>>,
    pub(super) eta: crate::eta::Eta,
}

/// What an import of databases brought in.
pub(super) enum Ended {
    /// The databases made (their names), the sites whose database wasn't, and why.
    Local {
        imported: Vec<String>,
        failed: Vec<(String, String)>,
        server: Db,
        port: u16,
    },
    Sql {
        server: Db,
        port: u16,
        name: String,
        project: Option<Uuid>,
    },
}

/// Local's sites or a .sql file being brought in: what it does, how far, how it ended.
pub(super) struct ImportJob {
    pub(super) step: Arc<Mutex<String>>,
    pub(super) fraction: Arc<Mutex<f32>>,
    done: Slot<Result<Ended, String>>,
    pub(super) eta: crate::eta::Eta,
}

/// WAMP's databases being taken over.
pub(super) struct WampJob {
    step: Arc<Mutex<String>>,
    progress: Arc<Mutex<Progress>>,
    done: Slot<Result<Vec<(Db, u16)>, String>>,
    copied: Arc<projects::Copied>,
    eta: crate::eta::Eta,
}

/// How a project is doing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum State {
    Stopped,
    Starting,
    Running,
    Failed,
}

/// What ended in the background, for the window that collects it.
pub(super) enum Event {
    /// Started; opened in the browser if asked.
    Started {
        id: Uuid,
        open: bool,
    },
    Failed {
        id: Uuid,
        error: String,
    },
    /// Its address in its database made Ronnie's by its start.
    Fixed(Uuid),
    /// To start again, its settings changed while it ran.
    Restart(Uuid),
    Imported(PathBuf),
    ImportFailed(String, String),
    Created {
        folder: PathBuf,
        php: Option<String>,
        db: Db,
    },
    CreateFailed(String, String),
    /// Xdebug there for this project's PHP: turned on.
    XdebugReady(Uuid),
    XdebugFailed(String),
    /// A server started by hand: on this port.
    DbStarted(u16),
    DbFailed(Db, String),
    Databases(Result<Ended, String>),
    Wamp(Result<Vec<(Db, u16)>, String>),
}

pub struct ProjData {
    pub(super) stack: Arc<Mutex<Stack>>,
    pub(super) running: HashSet<Uuid>,
    /// Starting, and whether to open it in the browser once it runs.
    starting: Vec<(Uuid, bool, Started)>,
    stopping: Vec<(Uuid, Slot<()>)>,
    /// Why a project didn't start, until it does.
    pub(super) errors: HashMap<Uuid, String>,
    restart_after: HashSet<Uuid>,
    pub(super) importing: Vec<Importing>,
    pub(super) creating: Vec<Creating>,
    /// When the folder of the projects was last read.
    pub(super) scanned: Option<Instant>,
    /// The port of the database server of each project running.
    pub(super) db_ports: HashMap<Uuid, u16>,
    /// What each project's folder holds ("WordPress 6.9.7"), read once.
    pub(super) found: HashMap<Uuid, projects::Found>,
    /// The database servers started by hand (without a project), and those starting (true) or stopping.
    pub(super) manual_dbs: Vec<Db>,
    db_jobs: Vec<(Db, bool, Started)>,
    fixed: Arc<Mutex<Vec<Uuid>>>,
    pub(super) xdebug: Option<XdebugJob>,
    pub(super) import: Option<ImportJob>,
    wamp: Option<WampJob>,
    wamp_checked: Option<(Instant, bool)>,
    /// When each project's logs were last shown (a dot on its card when errors came since).
    pub(super) logs_seen: HashMap<Uuid, SystemTime>,
    pub(super) logs_since: SystemTime,
}

impl Default for ProjData {
    fn default() -> Self {
        Self {
            stack: Arc::new(Mutex::new(Stack::default())),
            running: HashSet::new(),
            starting: Vec::new(),
            stopping: Vec::new(),
            errors: HashMap::new(),
            restart_after: HashSet::new(),
            importing: Vec::new(),
            creating: Vec::new(),
            scanned: None,
            db_ports: HashMap::new(),
            found: HashMap::new(),
            manual_dbs: Vec::new(),
            db_jobs: Vec::new(),
            fixed: Arc::new(Mutex::new(Vec::new())),
            xdebug: None,
            import: None,
            wamp: None,
            wamp_checked: None,
            logs_seen: HashMap::new(),
            logs_since: SystemTime::now(),
        }
    }
}

/// Runs `job` in a thread named `name`, its result in `slot`, the windows woken.
fn spawn<T: Send + 'static>(
    name: &str,
    slot: &Slot<T>,
    waker: &Waker,
    job: impl FnOnce() -> T + Send + 'static,
) {
    let (slot, waker) = (slot.clone(), waker.clone());
    let _ = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let result = job();
            *slot.lock().unwrap() = Some(result);
            waker.request_repaint();
        });
}

fn local_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost")
}

/// The database servers installed, the newest first (MySQL, then MariaDB).
pub(super) fn servers() -> Vec<Db> {
    Env::DATABASES
        .into_iter()
        .flat_map(|kind| {
            envs::installed(kind)
                .into_iter()
                .map(move |version| Db { kind, version })
        })
        .collect()
}

/// The server a site of Local's database goes to: the newest of its kind, else any.
pub(super) fn server_for(kind: Env) -> Option<Db> {
    let all = servers();
    all.iter()
        .find(|db| db.kind == kind)
        .or(all.first())
        .cloned()
}

/// A server of Ronnie's started for an import (unless it runs), and whether to stop it after.
fn borrow_server(stack: &Arc<Mutex<Stack>>, server: &Db) -> Result<(u16, bool), String> {
    let mut stack = stack.lock().unwrap();
    let was_alone = stack.db_alone(server);
    let port = stack.start_db_alone(server).map_err(|e| format!("{e:#}"))?;
    Ok((port, !was_alone))
}

fn give_back(stack: &Arc<Mutex<Stack>>, server: &Db, stop: bool) {
    if stop {
        stack.lock().unwrap().stop_db_alone(server);
    }
}

impl ProjData {
    pub(super) fn starting(&self, id: Uuid) -> bool {
        self.starting.iter().any(|(s, ..)| *s == id)
    }

    pub(super) fn busy(&self, id: Uuid) -> bool {
        self.starting(id) || self.stopping.iter().any(|(s, _)| *s == id)
    }

    pub(super) fn state(&self, id: Uuid) -> State {
        if self.busy(id) {
            State::Starting
        } else if self.running.contains(&id) {
            State::Running
        } else if self.errors.contains_key(&id) {
            State::Failed
        } else {
            State::Stopped
        }
    }

    /// Starts a project in the background; `open`: in the browser once it runs.
    pub(super) fn start(&mut self, start: Start, open: bool, waker: &Waker) {
        let id = start.project.id;
        if self.busy(id) {
            return;
        }
        let slot: Slot<_> = Arc::default();
        let (stack, fixed) = (self.stack.clone(), self.fixed.clone());
        spawn("project-start", &slot, waker, move || {
            let result = {
                let mut stack = stack.lock().unwrap();
                let result = stack.start(&start).map_err(|e| format!("{e:#}"));
                if let Some(id) = stack.fixed.take() {
                    fixed.lock().unwrap().push(id);
                }
                result
            };
            crate::log::info(&match &result {
                Ok(_) => format!("project {} started", start.project.name),
                Err(e) => format!("project {} not started: {e}", start.project.name),
            });
            result
        });
        self.starting.push((id, open, slot));
    }

    pub(super) fn stop(&mut self, id: Uuid, waker: &Waker) {
        if self.busy(id) || !self.running.contains(&id) {
            return;
        }
        let slot: Slot<()> = Arc::default();
        let stack = self.stack.clone();
        spawn("project-stop", &slot, waker, move || {
            stack.lock().unwrap().stop(id)
        });
        self.stopping.push((id, slot));
    }

    /// Stopped, then started again (its settings changed while it ran).
    pub(super) fn restart(&mut self, id: Uuid, waker: &Waker) {
        if !self.running.contains(&id) || self.busy(id) {
            return;
        }
        self.stop(id, waker);
        self.running.remove(&id);
        self.restart_after.insert(id);
    }

    /// Stops every project (Ronnie quits).
    pub fn stop_all(&mut self) {
        if let Ok(mut stack) = self.stack.lock() {
            stack.stop_all();
        }
    }

    /// Ronnie's database server behind a connection (on this computer, on the port of one of
    /// Ronnie's servers with data), and how it is doing; `projects`: the projects, to know which use it.
    pub(super) fn local_db_of(
        &self,
        conn: &crate::config::DbConnection,
        projects: &[projects::Project],
    ) -> Option<(Db, LocalServer)> {
        if conn.ssh.is_some()
            || conn.engine != crate::config::Engine::Mysql
            || !local_host(&conn.host)
        {
            return None;
        }
        let (db, _) = projects::local_servers()
            .into_iter()
            .find(|(_, port)| *port == conn.port)?;
        let uses =
            |p: &projects::Project| p.db.as_ref().is_some_and(|d| projects::same_data(d, &db));
        let busy = self
            .db_jobs
            .iter()
            .any(|(d, ..)| projects::same_data(d, &db))
            || projects.iter().any(|p| self.busy(p.id) && uses(p));
        let manual = self.manual_dbs.iter().any(|d| projects::same_data(d, &db));
        let for_project = projects
            .iter()
            .any(|p| self.running.contains(&p.id) && uses(p));
        let state = if busy {
            LocalServer::Busy
        } else if manual || for_project {
            LocalServer::Running { manual }
        } else {
            LocalServer::Stopped
        };
        Some((db, state))
    }

    /// A database server of Ronnie's started by hand, in the background.
    pub(super) fn db_start(&mut self, db: Db, waker: &Waker) {
        if self
            .db_jobs
            .iter()
            .any(|(d, ..)| projects::same_data(d, &db))
        {
            return;
        }
        let slot: Slot<_> = Arc::default();
        let (stack, server) = (self.stack.clone(), db.clone());
        spawn("db-start", &slot, waker, move || {
            let result = stack
                .lock()
                .unwrap()
                .start_db_alone(&server)
                .map(Some)
                .map_err(|e| format!("{e:#}"));
            crate::log::info(&match &result {
                Ok(_) => format!("{} started by hand", server.label("")),
                Err(e) => format!("{} not started: {e}", server.label("")),
            });
            result
        });
        self.db_jobs.push((db, true, slot));
    }

    /// A database server started by hand stopped (unless a project started uses it).
    pub(super) fn db_stop(&mut self, db: Db, waker: &Waker) {
        if self
            .db_jobs
            .iter()
            .any(|(d, ..)| projects::same_data(d, &db))
        {
            return;
        }
        let slot: Slot<_> = Arc::default();
        let (stack, server) = (self.stack.clone(), db.clone());
        spawn("db-stop", &slot, waker, move || {
            stack.lock().unwrap().stop_db_alone(&server);
            Ok(None)
        });
        self.db_jobs.push((db, false, slot));
    }

    /// A project from elsewhere copied into the folder of the projects.
    pub(super) fn import_folder(&mut self, folder: PathBuf, dir: PathBuf, waker: &Waker) {
        let _ = std::fs::create_dir_all(&dir);
        let name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let slot: Slot<_> = Arc::default();
        let copied = Arc::new(projects::Copied::default());
        let count = copied.clone();
        spawn("project-import", &slot, waker, move || {
            projects::import(&folder, &dir, &count).map_err(|e| format!("{e:#}"))
        });
        self.importing.push(Importing {
            name,
            copied,
            done: slot,
            eta: Default::default(),
        });
    }

    /// A new WordPress made in the folder of the projects (see `projects::new_wordpress`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new_wordpress(
        &mut self,
        dir: PathBuf,
        name: String,
        version: String,
        php: Option<String>,
        db: Db,
        french: bool,
        waker: &Waker,
    ) {
        let slot: Slot<_> = Arc::default();
        let (stack, folder_name, server) = (self.stack.clone(), name.clone(), db.clone());
        spawn("new-wordpress", &slot, waker, move || {
            let result =
                projects::new_wordpress(&stack, &dir, &folder_name, &version, &server, french)
                    .map_err(|e| format!("{e:#}"));
            crate::log::info(&match &result {
                Ok(_) => format!("WordPress {folder_name} made"),
                Err(e) => format!("WordPress {folder_name} not made: {e}"),
            });
            result
        });
        self.creating.push(Creating {
            name,
            php,
            db,
            done: slot,
        });
    }

    /// Xdebug downloaded for `php`, then turned on for project `id`.
    pub(super) fn install_xdebug(&mut self, id: Uuid, php: String, waker: &Waker) {
        if self.xdebug.is_some() {
            return;
        }
        let progress = Arc::new(Mutex::new(Progress::default()));
        let slot: Slot<_> = Arc::default();
        let (p, version, w) = (progress.clone(), php.clone(), waker.clone());
        spawn("xdebug-install", &slot, waker, move || {
            let result = envs::install_xdebug(&version, &p, &w).map_err(|e| format!("{e:#}"));
            crate::log::info(&match &result {
                Ok(()) => format!("Xdebug installed for PHP {version}"),
                Err(e) => format!("Xdebug not installed for PHP {version}: {e}"),
            });
            result
        });
        self.xdebug = Some(XdebugJob {
            id,
            php,
            progress,
            done: slot,
            eta: Default::default(),
        });
    }

    /// Local's databases brought in, the server started once for all of them.
    pub(super) fn import_local(
        &mut self,
        sites: Vec<(LocalSite, String)>,
        server: Db,
        t: &'static Strings,
        waker: &Waker,
    ) {
        let job = ImportJob {
            step: Arc::default(),
            fraction: Arc::default(),
            done: Arc::default(),
            eta: Default::default(),
        };
        let (step, fraction, stack, w) = (
            job.step.clone(),
            job.fraction.clone(),
            self.stack.clone(),
            waker.clone(),
        );
        spawn("local-import", &job.done, waker, move || {
            let result = local_import(&sites, &server, &stack, t, &step, &fraction, &w);
            crate::log::info(&match &result {
                Ok(Ended::Local {
                    imported, failed, ..
                }) => format!(
                    "Local's sites imported: {}, not: {}",
                    imported.len(),
                    failed
                        .iter()
                        .map(|(n, e)| format!("{n} ({e})"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                Err(e) => format!("Local's sites not imported: {e}"),
                _ => String::new(),
            });
            result
        });
        self.import = Some(job);
    }

    /// A .sql file loaded into a new database of `server`.
    pub(super) fn import_sql(
        &mut self,
        path: PathBuf,
        server: Db,
        name: String,
        project: Option<Uuid>,
        t: &'static Strings,
        waker: &Waker,
    ) {
        let job = ImportJob {
            step: Arc::default(),
            fraction: Arc::default(),
            done: Arc::default(),
            eta: Default::default(),
        };
        let (step, fraction, stack, w) = (
            job.step.clone(),
            job.fraction.clone(),
            self.stack.clone(),
            waker.clone(),
        );
        spawn("sql-import", &job.done, waker, move || {
            let say = |text: String| {
                *step.lock().unwrap() = text;
                w.request_repaint();
            };
            let result = (|| {
                say(t.import_step_server.replace("{name}", &server.label("")));
                let (port, stop) = borrow_server(&stack, &server)?;
                say(t.sql_step_load.replace(
                    "{file}",
                    &path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                ));
                let loaded = crate::db::load_into(port, &name, &path, &fraction, &w);
                give_back(&stack, &server, stop);
                loaded.map_err(|e| {
                    if e == crate::db::EXISTS {
                        t.sql_exists.replace("{name}", &name)
                    } else {
                        e
                    }
                })?;
                Ok(Ended::Sql {
                    server: server.clone(),
                    port,
                    name: name.clone(),
                    project,
                })
            })();
            crate::log::info(&match &result {
                Ok(_) => format!(
                    "{} loaded into {name} ({})",
                    path.display(),
                    server.label("")
                ),
                Err(e) => format!("{} not loaded: {e}", path.display()),
            });
            result
        });
        self.import = Some(job);
    }

    /// What the import of databases does, how far, how long it still takes.
    pub(super) fn import_state(&mut self, t: &Strings) -> Option<(String, f32, String)> {
        let job = self.import.as_mut()?;
        let fraction = *job.fraction.lock().unwrap();
        Some((
            job.step.lock().unwrap().clone(),
            fraction,
            job.eta.said(fraction, t),
        ))
    }

    /// WAMP's databases taken over in the background, unless already under way.
    pub(super) fn wamp_start(&mut self, wamps: Vec<WampData>, t: &'static Strings, waker: &Waker) {
        if self.wamp.is_some() {
            return;
        }
        let job = WampJob {
            step: Arc::default(),
            progress: Arc::default(),
            done: Arc::default(),
            copied: Arc::default(),
            eta: Default::default(),
        };
        let (step, progress, copied, w) = (
            job.step.clone(),
            job.progress.clone(),
            job.copied.clone(),
            waker.clone(),
        );
        spawn("wamp-import", &job.done, waker, move || {
            let result =
                wamp_import(&wamps, t, &step, &progress, &copied, &w).map_err(|e| format!("{e:#}"));
            crate::log::info(&match &result {
                Ok(dbs) => format!(
                    "WAMP's databases imported: {}",
                    dbs.iter()
                        .map(|(db, _)| db.label(""))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                Err(e) => format!("WAMP's databases not imported: {e}"),
            });
            result
        });
        self.wamp = Some(job);
    }

    /// Whether WAMP has databases not imported yet (read again every few seconds).
    pub(super) fn wamp_to_import(&mut self) -> bool {
        if self
            .wamp_checked
            .is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(5))
        {
            let pending = projects::wamp_data().iter().any(|w| {
                !projects::has_data(&Db {
                    kind: w.kind,
                    version: w.version.clone(),
                })
            });
            self.wamp_checked = Some((Instant::now(), pending));
        }
        self.wamp_checked.is_some_and(|(_, pending)| pending)
    }

    /// What WAMP's import does now, how far and how long it still takes: its download, then the copy.
    pub(super) fn wamp_state(&mut self, t: &Strings) -> Option<(String, Option<f32>, String)> {
        let job = self.wamp.as_mut()?;
        let p = *job.progress.lock().unwrap();
        let downloading = (p.total > 0 && !p.unpacking && p.received < p.total)
            .then(|| p.received as f32 / p.total as f32);
        let fraction = downloading.or_else(|| job.copied.fraction());
        let left = fraction.map(|f| job.eta.said(f, t)).unwrap_or_default();
        Some((job.step.lock().unwrap().clone(), fraction, left))
    }

    /// Whether something is under way that needs the window drawn again soon (progress shown).
    pub(super) fn moving(&self) -> bool {
        !self.starting.is_empty()
            || !self.stopping.is_empty()
            || !self.importing.is_empty()
            || !self.creating.is_empty()
            || self.xdebug.is_some()
            || self.import.is_some()
            || self.wamp.is_some()
            || !self.db_jobs.is_empty()
    }

    /// What ended since the last call.
    pub(super) fn poll(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        for id in std::mem::take(&mut *self.fixed.lock().unwrap()) {
            events.push(Event::Fixed(id));
        }
        for (id, open, slot) in std::mem::take(&mut self.starting) {
            let result = slot.lock().unwrap().take();
            match result {
                None => self.starting.push((id, open, slot)),
                Some(Ok(db_port)) => {
                    self.running.insert(id);
                    if let Some(port) = db_port {
                        self.db_ports.insert(id, port);
                    }
                    self.errors.remove(&id);
                    events.push(Event::Started { id, open });
                }
                Some(Err(error)) => {
                    self.errors.insert(id, error.clone());
                    events.push(Event::Failed { id, error });
                }
            }
        }
        for (id, slot) in std::mem::take(&mut self.stopping) {
            if slot.lock().unwrap().take().is_some() {
                self.running.remove(&id);
                self.db_ports.remove(&id);
            } else {
                self.stopping.push((id, slot));
            }
        }
        let ready: Vec<Uuid> = self
            .restart_after
            .iter()
            .copied()
            .filter(|id| !self.busy(*id))
            .collect();
        for id in ready {
            self.restart_after.remove(&id);
            events.push(Event::Restart(id));
        }
        for job in std::mem::take(&mut self.importing) {
            let result = job.done.lock().unwrap().take();
            match result {
                None => self.importing.push(job),
                Some(Ok(folder)) => {
                    self.scanned = None;
                    events.push(Event::Imported(folder));
                }
                Some(Err(e)) => events.push(Event::ImportFailed(job.name, e)),
            }
        }
        for job in std::mem::take(&mut self.creating) {
            let result = job.done.lock().unwrap().take();
            match result {
                None => self.creating.push(job),
                Some(Ok(folder)) => {
                    self.scanned = None;
                    events.push(Event::Created {
                        folder,
                        php: job.php,
                        db: job.db,
                    });
                }
                Some(Err(e)) => events.push(Event::CreateFailed(job.name, e)),
            }
        }
        if let Some(result) = self
            .xdebug
            .as_ref()
            .and_then(|job| job.done.lock().unwrap().take())
            && let Some(job) = self.xdebug.take()
        {
            match result {
                Ok(()) if envs::has_xdebug(&job.php) => events.push(Event::XdebugReady(job.id)),
                Ok(()) => {}
                Err(e) => events.push(Event::XdebugFailed(e)),
            }
        }
        for (db, start, slot) in std::mem::take(&mut self.db_jobs) {
            let result = slot.lock().unwrap().take();
            match result {
                None => self.db_jobs.push((db, start, slot)),
                Some(Ok(port)) if start => {
                    if !self.manual_dbs.iter().any(|d| projects::same_data(d, &db)) {
                        self.manual_dbs.push(db);
                    }
                    events.push(Event::DbStarted(port.unwrap_or_default()));
                }
                Some(Ok(_)) => self.manual_dbs.retain(|d| !projects::same_data(d, &db)),
                Some(Err(e)) => events.push(Event::DbFailed(db, e)),
            }
        }
        if let Some(result) = self
            .import
            .as_ref()
            .and_then(|job| job.done.lock().unwrap().take())
        {
            self.import = None;
            events.push(Event::Databases(result));
        }
        if let Some(result) = self
            .wamp
            .as_ref()
            .and_then(|job| job.done.lock().unwrap().take())
        {
            self.wamp = None;
            self.wamp_checked = None;
            events.push(Event::Wamp(result));
        }
        events
    }
}

/// Local's databases brought in (off the interface's thread): each site's database read (live from
/// Local if the site runs there, else its latest dump), then loaded under the name chosen (refused
/// if the server has it already). A site that fails doesn't stop the others.
fn local_import(
    sites: &[(LocalSite, String)],
    server: &Db,
    stack: &Arc<Mutex<Stack>>,
    t: &'static Strings,
    step: &Arc<Mutex<String>>,
    fraction: &Arc<Mutex<f32>>,
    waker: &Waker,
) -> Result<Ended, String> {
    let say = |text: String| {
        *step.lock().unwrap() = text;
        *fraction.lock().unwrap() = 0.0;
        waker.request_repaint();
    };
    say(t.import_step_server.replace("{name}", &server.label("")));
    let (port, stop) = borrow_server(stack, server)?;
    let (mut imported, mut failed) = (Vec::new(), Vec::new());
    for (site, database) in sites {
        let result = (|| -> Result<(), String> {
            let temp = std::env::temp_dir().join(format!("ronnie-local-{database}.sql"));
            let dump = if site.db_runs() {
                say(t.local_step_dump.replace("{name}", &site.name));
                crate::db::dump_from(
                    site.db_port.unwrap_or_default(),
                    &site.user,
                    &site.password,
                    &site.database,
                    &temp,
                    fraction,
                    waker,
                )?;
                temp.clone()
            } else {
                site.dump().ok_or_else(|| t.local_db_none.to_owned())?
            };
            say(t.local_step_load.replace("{name}", &site.name));
            let loaded = crate::db::load_into(port, database, &dump, fraction, waker);
            let _ = std::fs::remove_file(&temp);
            loaded.map_err(|e| {
                if e == crate::db::EXISTS {
                    t.sql_exists.replace("{name}", database)
                } else {
                    e
                }
            })
        })();
        match result {
            Ok(()) => imported.push(database.clone()),
            Err(e) => failed.push((site.name.clone(), e)),
        }
    }
    give_back(stack, server, stop);
    Ok(Ended::Local {
        imported,
        failed,
        server: server.clone(),
        port,
    })
}

/// WAMP's import itself (off the interface's thread): each server's version installed, WAMP's
/// services stopped if its data is to be copied, its data and settings copied; each server and its port.
fn wamp_import(
    wamps: &[WampData],
    t: &'static Strings,
    step: &Arc<Mutex<String>>,
    progress: &Arc<Mutex<Progress>>,
    copied: &projects::Copied,
    waker: &Waker,
) -> anyhow::Result<Vec<(Db, u16)>> {
    let say = |text: String| {
        *step.lock().unwrap() = text;
        waker.request_repaint();
    };
    let dbs: Vec<Db> = wamps
        .iter()
        .map(|w| Db {
            kind: w.kind,
            version: w.version.clone(),
        })
        .collect();
    for db in &dbs {
        if !envs::is_installed(db.kind, &db.version) {
            say(t.wamp_step_download.replace("{name}", &db.label("")));
            *progress.lock().unwrap() = Progress::default();
            envs::install(
                db.kind,
                &envs::release_of(db.kind, &db.version)?,
                progress,
                waker,
            )?;
        }
    }
    *progress.lock().unwrap() = Progress::default();
    if dbs.iter().any(|db| !projects::has_data(db)) {
        say(t.wamp_step_stop.to_owned());
        projects::stop_wamp_services(wamps)?;
    }
    for (wamp, db) in wamps.iter().zip(&dbs) {
        say(t.wamp_step_copy.replace("{name}", &db.label("")));
        projects::import_wamp(wamp, db, copied)?;
    }
    Ok(wamps
        .iter()
        .zip(dbs)
        .map(|(wamp, db)| (db, wamp.port))
        .collect())
}
