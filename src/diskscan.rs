//! What takes the room on a disk (or in a folder): walked when asked, never by itself, and the result
//! kept (`disk-scans.json`) to be shown again at once until it is asked anew.
//!
//! Sizes are what files really take on the disk (blocks; on Windows, their length). Links aren't
//! followed, a file with several hard links counts once, other volumes and files only in the cloud are
//! left out. Only what weighs something is kept by name: the rest shows as one line.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Below this, a file or a folder isn't kept by name (more on a big disk: see `flatten`).
const SMALL: u64 = 1 << 20;
/// The scans kept, one for each disk or folder, the latest first.
const KEPT: usize = 8;
/// The biggest files listed.
const BIGGEST: usize = 200;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Node {
    pub name: String,
    pub size: u64,
    /// Files in it, at any depth (1 for a file).
    pub files: u64,
    pub dir: bool,
    pub parent: u32,
    /// Its children follow one another in the list, the biggest first.
    first: u32,
    count: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Scan {
    pub root: PathBuf,
    /// When it ended (Unix seconds), and how long it took.
    pub at: i64,
    pub seconds: u64,
    /// Folders the system wouldn't let us read.
    pub denied: u64,
    /// The root first.
    pub nodes: Vec<Node>,
    #[serde(skip)]
    pub biggest: Vec<u32>,
}

impl Scan {
    pub fn kids(&self, node: usize) -> std::ops::Range<usize> {
        let Some(n) = self.nodes.get(node) else { return 0..0 };
        let first = (n.first as usize).min(self.nodes.len());
        first..(first + n.count as usize).min(self.nodes.len())
    }

    /// The deepest folder still there along these names, and how many of them were found.
    pub fn find(&self, names: &[String]) -> (usize, usize) {
        let mut at = 0;
        for (i, name) in names.iter().enumerate() {
            match self.kids(at).find(|&k| self.nodes[k].dir && self.nodes[k].name == *name) {
                Some(k) => at = k,
                None => return (at, i),
            }
        }
        (at, names.len())
    }

    /// The names from the root to this node.
    pub fn names(&self, node: usize) -> Vec<String> {
        let mut names = Vec::new();
        let mut at = node;
        // A parent always comes before its children.
        while let Some(n) = self.nodes.get(at).filter(|n| at > 0 && (n.parent as usize) < at) {
            names.push(n.name.clone());
            at = n.parent as usize;
        }
        names.reverse();
        names
    }

    pub fn path(&self, node: usize) -> PathBuf {
        self.names(node).iter().fold(self.root.clone(), |p, n| p.join(n))
    }

    fn list_biggest(&mut self) {
        let mut files: Vec<u32> = (0..self.nodes.len() as u32).filter(|&i| !self.nodes[i as usize].dir).collect();
        files.sort_by_key(|&i| std::cmp::Reverse(self.nodes[i as usize].size));
        files.truncate(BIGGEST);
        self.biggest = files;
    }
}

/// A scan going on.
pub struct Run {
    pub root: PathBuf,
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    denied: AtomicU64,
    cancel: AtomicBool,
}

impl Run {
    fn new(root: PathBuf) -> Self {
        Self { root, files: AtomicU64::new(0), bytes: AtomicU64::new(0), denied: AtomicU64::new(0), cancel: AtomicBool::new(false) }
    }
}

#[derive(Default, Clone)]
pub struct State {
    opened: bool,
    /// The kept scans were read.
    pub loaded: bool,
    pub scans: Vec<Arc<Scan>>,
    pub run: Option<Arc<Run>>,
    /// The last scan failed: its root, why.
    pub error: Option<(PathBuf, String)>,
}

/// The scans, shared by the windows; one at a time, going on when its page is left.
#[derive(Default)]
pub struct Disk {
    state: Arc<Mutex<State>>,
}

fn store() -> Option<PathBuf> {
    crate::config::config_dir().map(|d| d.join("disk-scans.json"))
}

fn load() -> Vec<Arc<Scan>> {
    let Some(text) = store().and_then(|p| std::fs::read_to_string(p).ok()) else { return Vec::new() };
    match serde_json::from_str::<Vec<Scan>>(&text) {
        Ok(scans) => scans
            .into_iter()
            .filter(|s| !s.nodes.is_empty())
            .map(|mut s| {
                s.list_biggest();
                Arc::new(s)
            })
            .collect(),
        Err(e) => {
            crate::log::info(&format!("Disk scans unreadable: {e}"));
            Vec::new()
        }
    }
}

impl Disk {
    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    /// Reads the kept scans, the first time.
    pub fn open(&self, ctx: &crate::waker::Waker) {
        if std::mem::replace(&mut self.state.lock().unwrap().opened, true) {
            return;
        }
        let (state, ctx) = (self.state.clone(), ctx.clone());
        std::thread::spawn(move || {
            let scans = load();
            let mut s = state.lock().unwrap();
            s.scans = scans;
            s.loaded = true;
            drop(s);
            ctx.request_repaint();
        });
    }

    /// Walks `root`; `keep`: the result is written.
    pub fn start(&self, root: PathBuf, keep: bool, ctx: &crate::waker::Waker) {
        let run = Arc::new(Run::new(root));
        {
            let mut s = self.state.lock().unwrap();
            if s.run.is_some() || !s.loaded {
                return;
            }
            s.run = Some(run.clone());
            s.error = None;
        }
        let (state, ctx) = (self.state.clone(), ctx.clone());
        std::thread::spawn(move || {
            let done = AtomicBool::new(false);
            let result = std::thread::scope(|scope| {
                // The counts shown move while it works.
                scope.spawn(|| {
                    while !done.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(250));
                        ctx.request_repaint();
                    }
                });
                let result = scan(&run);
                done.store(true, Ordering::Relaxed);
                result
            });
            let mut s = state.lock().unwrap();
            // Cancelled: another may have started since.
            if s.run.as_ref().is_some_and(|r| Arc::ptr_eq(r, &run)) {
                s.run = None;
                match result {
                    Ok(Some(scan)) => {
                        s.scans.retain(|o| o.root != scan.root);
                        s.scans.insert(0, Arc::new(scan));
                        s.scans.truncate(KEPT);
                        let scans = s.scans.clone();
                        if keep && let Some(path) = store() {
                            let scans: Vec<&Scan> = scans.iter().map(|s| &**s).collect();
                            if let Err(e) = serde_json::to_string(&scans).map_err(std::io::Error::other).and_then(|text| crate::claude::write_atomic(&path, &text)) {
                                crate::log::info(&format!("Disk scans not saved: {e}"));
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(e) => s.error = Some((run.root.clone(), e.to_string())),
                }
            }
            drop(s);
            ctx.request_repaint();
        });
    }

    /// Stops the scan going on: what was kept before stays.
    pub fn cancel(&self) {
        if let Some(run) = self.state.lock().unwrap().run.take() {
            run.cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// A folder met, before what is in it is added up. A parent always comes before its children.
struct Dir {
    parent: u32,
    name: String,
    size: u64,
    files: u64,
    big: Vec<(String, u64)>,
}

struct Queue {
    todo: Vec<(u32, PathBuf)>,
    dirs: Vec<Dir>,
    busy: usize,
}

/// What a folder holds itself.
#[derive(Default)]
struct Content {
    size: u64,
    files: u64,
    big: Vec<(String, u64)>,
    dirs: Vec<(String, PathBuf)>,
}

/// None: cancelled.
fn scan(run: &Run) -> std::io::Result<Option<Scan>> {
    let started = Instant::now();
    // The root must be readable; what is refused below is only counted.
    std::fs::read_dir(&run.root)?;
    let volumes = volumes(&run.root)?;
    let linked = Mutex::new(HashSet::new());
    let queue = Mutex::new(Queue { todo: vec![(0, run.root.clone())], dirs: vec![Dir { parent: 0, name: String::new(), size: 0, files: 0, big: Vec::new() }], busy: 0 });
    let more = Condvar::new();
    // A few at once: a disk answers several faster, and the machine stays usable.
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let (id, path) = {
                        let mut q = queue.lock().unwrap();
                        loop {
                            if run.cancel.load(Ordering::Relaxed) {
                                return;
                            }
                            if let Some(next) = q.todo.pop() {
                                q.busy += 1;
                                break next;
                            }
                            if q.busy == 0 {
                                return;
                            }
                            q = more.wait_timeout(q, Duration::from_millis(200)).unwrap().0;
                        }
                    };
                    let content = read(&path, &volumes, &linked, run);
                    let mut q = queue.lock().unwrap();
                    q.busy -= 1;
                    let dir = &mut q.dirs[id as usize];
                    (dir.size, dir.files, dir.big) = (content.size, content.files, content.big);
                    for (name, path) in content.dirs {
                        let child = q.dirs.len() as u32;
                        q.dirs.push(Dir { parent: id, name, size: 0, files: 0, big: Vec::new() });
                        q.todo.push((child, path));
                    }
                    more.notify_all();
                }
            });
        }
    });
    if run.cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let nodes = flatten(queue.into_inner().unwrap().dirs);
    let mut scan = Scan { root: run.root.clone(), at: chrono::Local::now().timestamp(), seconds: started.elapsed().as_secs(), denied: run.denied.load(Ordering::Relaxed), nodes, biggest: Vec::new() };
    scan.list_biggest();
    Ok(Some(scan))
}

fn read(path: &Path, volumes: &[u64], linked: &Mutex<HashSet<(u64, u64)>>, run: &Run) -> Content {
    let mut content = Content::default();
    let Ok(entries) = std::fs::read_dir(path) else {
        run.denied.fetch_add(1, Ordering::Relaxed);
        return content;
    };
    for entry in entries.flatten() {
        if run.cancel.load(Ordering::Relaxed) {
            break;
        }
        // The entry itself, not what a link points to.
        let Ok(meta) = entry.metadata() else { continue };
        let kind = meta.file_type();
        let name = || entry.file_name().to_string_lossy().into_owned();
        if kind.is_dir() {
            let path = entry.path();
            // macOS shows the data volume a second time here.
            if (cfg!(target_os = "macos") && path == Path::new("/System/Volumes")) || !on_volumes(&meta, volumes) || in_cloud(&meta) {
                continue;
            }
            content.dirs.push((name(), path));
        } else if kind.is_file() {
            let size = if first_link(&meta, linked) { size_on_disk(&meta) } else { 0 };
            content.files += 1;
            content.size += size;
            if size >= SMALL {
                content.big.push((name(), size));
            }
        }
    }
    run.files.fetch_add(content.files, Ordering::Relaxed);
    run.bytes.fetch_add(content.size, Ordering::Relaxed);
    content
}

/// The volumes walked: the root's own. macOS's system disk is two, joined.
#[cfg(unix)]
fn volumes(root: &Path) -> std::io::Result<Vec<u64>> {
    use std::os::unix::fs::MetadataExt;
    let own = std::fs::metadata(root)?.dev();
    let system: Vec<u64> = if cfg!(target_os = "macos") { ["/", "/System/Volumes/Data"].iter().filter_map(|p| Some(std::fs::metadata(p).ok()?.dev())).collect() } else { Vec::new() };
    Ok(if system.contains(&own) { system } else { vec![own] })
}

#[cfg(unix)]
fn on_volumes(meta: &std::fs::Metadata, volumes: &[u64]) -> bool {
    use std::os::unix::fs::MetadataExt;
    volumes.contains(&meta.dev())
}

#[cfg(unix)]
fn size_on_disk(meta: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.blocks() * 512
}

#[cfg(unix)]
fn first_link(meta: &std::fs::Metadata, linked: &Mutex<HashSet<(u64, u64)>>) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.nlink() < 2 || linked.lock().unwrap().insert((meta.dev(), meta.ino()))
}

/// Windows: a volume mounted in a folder is a link, not followed.
#[cfg(windows)]
fn volumes(_root: &Path) -> std::io::Result<Vec<u64>> {
    Ok(Vec::new())
}

#[cfg(windows)]
fn on_volumes(_meta: &std::fs::Metadata, _volumes: &[u64]) -> bool {
    true
}

#[cfg(windows)]
fn size_on_disk(meta: &std::fs::Metadata) -> u64 {
    if in_cloud(meta) { 0 } else { meta.len() }
}

#[cfg(windows)]
fn first_link(_meta: &std::fs::Metadata, _linked: &Mutex<HashSet<(u64, u64)>>) -> bool {
    true
}

/// Only in the cloud (iCloud, OneDrive): reading the folder would download it.
#[cfg(target_os = "macos")]
fn in_cloud(meta: &std::fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    const SF_DATALESS: u32 = 0x4000_0000;
    meta.st_flags() & SF_DATALESS != 0
}

#[cfg(windows)]
fn in_cloud(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // FILE_ATTRIBUTE_OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS.
    meta.file_attributes() & (0x1000 | 0x4_0000 | 0x40_0000) != 0
}

#[cfg(all(unix, not(target_os = "macos")))]
fn in_cloud(_meta: &std::fs::Metadata) -> bool {
    false
}

/// The folders added up, then only what weighs something kept, each one's children side by side.
fn flatten(mut dirs: Vec<Dir>) -> Vec<Node> {
    for i in (1..dirs.len()).rev() {
        let (parent, size, files) = (dirs[i].parent as usize, dirs[i].size, dirs[i].files);
        dirs[parent].size += size;
        dirs[parent].files += files;
    }
    let small = SMALL.max(dirs[0].size / 50_000);
    let mut kids: std::collections::HashMap<u32, Vec<u32>> = std::collections::HashMap::new();
    for (i, d) in dirs.iter().enumerate().skip(1).filter(|(_, d)| d.size >= small) {
        kids.entry(d.parent).or_default().push(i as u32);
    }
    let mut nodes = vec![Node { name: String::new(), size: dirs[0].size, files: dirs[0].files, dir: true, parent: 0, first: 0, count: 0 }];
    // Each node's folder (None: a file), in step with `nodes`.
    let mut from = vec![Some(0u32)];
    let mut at = 0;
    while at < nodes.len() {
        if let Some(id) = from[at] {
            let mut list: Vec<(String, u64, u64, Option<u32>)> = std::mem::take(&mut dirs[id as usize].big).into_iter().filter(|(_, size)| *size >= small).map(|(name, size)| (name, size, 1, None)).collect();
            for k in kids.remove(&id).unwrap_or_default() {
                let d = &mut dirs[k as usize];
                list.push((std::mem::take(&mut d.name), d.size, d.files, Some(k)));
            }
            list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            nodes[at].first = nodes.len() as u32;
            nodes[at].count = list.len() as u32;
            for (name, size, files, dir) in list {
                nodes.push(Node { name, size, files, dir: dir.is_some(), parent: at as u32, first: 0, count: 0 });
                from.push(dir);
            }
        }
        at += 1;
    }
    nodes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_up_a_folder() {
        let root = std::env::temp_dir().join(format!("ronnie-diskscan-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("a/deep")).unwrap();
        std::fs::create_dir_all(root.join("b")).unwrap();
        std::fs::write(root.join("a/deep/big.bin"), vec![1u8; 3 << 20]).unwrap();
        std::fs::write(root.join("b/medium.bin"), vec![1u8; 2 << 20]).unwrap();
        std::fs::write(root.join("b/tiny.txt"), "x").unwrap();
        #[cfg(unix)]
        {
            // Neither a second name nor a link, nor a loop, counts again.
            std::fs::hard_link(root.join("a/deep/big.bin"), root.join("a/deep/same.bin")).unwrap();
            std::os::unix::fs::symlink(&root, root.join("b/loop")).unwrap();
        }
        let scan = scan(&Run::new(root.clone())).unwrap().unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        let kids: Vec<&str> = scan.kids(0).map(|k| scan.nodes[k].name.as_str()).collect();
        assert_eq!(kids, ["a", "b"]);
        assert_eq!(scan.nodes[0].files, if cfg!(unix) { 4 } else { 3 });
        assert!((5 << 20..6 << 20).contains(&scan.nodes[0].size), "{}", scan.nodes[0].size);
        let (deep, found) = scan.find(&["a".into(), "deep".into(), "gone".into()]);
        assert_eq!((scan.path(deep), found), (root.join("a").join("deep"), 2));
        let biggest: Vec<u64> = scan.biggest.iter().map(|&i| scan.nodes[i as usize].size >> 20).collect();
        assert_eq!(biggest, [3, 2]);
        // As kept and read again.
        let again: Scan = serde_json::from_str(&serde_json::to_string(&scan).unwrap()).unwrap();
        assert_eq!(again.kids(0), scan.kids(0));
    }

    #[test]
    fn a_missing_root_is_an_error_and_a_cancelled_scan_nothing() {
        assert!(scan(&Run::new("/nowhere/at/all".into())).is_err());
        let run = Run::new(std::env::temp_dir());
        run.cancel.store(true, Ordering::Relaxed);
        assert!(scan(&run).unwrap().is_none());
    }

    /// `RONNIE_SCAN=<folder> cargo test scans_for_real -- --ignored --nocapture`, to compare with `du`.
    #[test]
    #[ignore]
    fn scans_for_real() {
        let root = std::env::var("RONNIE_SCAN").unwrap();
        let s = scan(&Run::new(root.into())).unwrap().unwrap();
        println!("{} KiB, {} files, {} nodes, {} denied, {} s", s.nodes[0].size / 1024, s.nodes[0].files, s.nodes.len(), s.denied, s.seconds);
    }
}
