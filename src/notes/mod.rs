//! Notes, without their drawing: folders of Markdown notes kept in notes.json (every note and folder
//! with an id and the date of its last change, deletions kept as marks), the bin, the list a folder
//! shows, what the menus do, and the tables' cells changed in place. The window draws them
//! (ui/shell/notespage.rs, ui/noteedit.rs); `md` holds the Markdown, `live` how a note is laid out.

use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::TimeZone as _;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config;
use crate::i18n::Strings;

pub mod live;
pub mod md;

pub use md::title_of;

/// Notes in the bin are deleted for good after this long.
const TRASH_DAYS: i64 = 30;
/// The folder (in the config folder) holding the images and files put in notes; links to them start with it.
pub const FILES_DIR: &str = "notes-files";
/// The marks of notes deleted for good are kept this long (a machine not synced since then gets
/// them back).
const GONE_DAYS: i64 = 365;

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Store {
    pub folders: Vec<Folder>,
    pub notes: Vec<Note>,
    /// Notes deleted for good: their id and when, so that a sync deletes them elsewhere too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gone: Vec<Gone>,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
pub struct Gone {
    pub id: Uuid,
    pub at: i64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Folder {
    pub id: Uuid,
    pub name: String,
    /// The folder it is in (None: at the top, in the sidebar).
    #[serde(default)]
    pub parent: Option<Uuid>,
    /// Last change, in milliseconds since 1970.
    pub updated: i64,
    /// Deleted: kept as a mark so that a sync deletes it elsewhere too.
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Note {
    pub id: Uuid,
    /// None: the "Notes" folder, where notes go by default.
    #[serde(default)]
    pub folder: Option<Uuid>,
    /// Markdown; its first line is its title.
    pub text: String,
    pub created: i64,
    pub updated: i64,
    #[serde(default)]
    pub pinned: bool,
    /// When it went to the bin.
    #[serde(default)]
    pub trashed: Option<i64>,
}

/// A folder of the sidebar's section, or the bin.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Place {
    Folder(Option<Uuid>),
    Trash,
}

/// A row of the sidebar's section: a folder at the top, a note in no folder, or the bin.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Entry {
    Place(Place),
    Note(Uuid),
}

/// A change asked from a menu or a click.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Select(Uuid),
    Place(Place),
    Pin(Uuid, bool),
    Move(Uuid, Option<Uuid>),
    /// A copy of the note, next to it, its title marked as a copy.
    Duplicate(Uuid),
    Trash(Uuid),
    Restore(Uuid),
    Purge(Uuid),
    EmptyTrash,
    NewFolder,
    /// A folder inside this one (named in the list).
    NewSubfolder(Option<Uuid>),
    RenameFolder(Uuid),
    DeleteFolder(Uuid),
    NewNote,
    /// A new note in this folder.
    NewNoteIn(Option<Uuid>),
    /// A note shown where it is.
    Open(Uuid),
    /// The page closes.
    Close,
}

impl Action {
    /// Whether the page opens for it (to show what it did).
    pub fn shows(&self) -> bool {
        matches!(self, Action::Select(_) | Action::Place(_) | Action::NewFolder | Action::NewSubfolder(_) | Action::NewNote | Action::NewNoteIn(_) | Action::Open(_) | Action::Duplicate(_))
    }
}

/// A line prefix the toolbar's buttons put or take away.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Prefix {
    Heading,
    Bullet,
    Numbered,
    Check,
    Quote,
}

/// What a button of the toolbar (or ⌘ B, ⌘ I) does to the note.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Format {
    Heading,
    Bold,
    Italic,
    Strike,
    Code,
    Link,
    Bullet,
    Numbered,
    Check,
    Quote,
    Rule,
    Table,
    Image,
    Attach,
}

impl Format {
    /// The toolbar's buttons, in groups (None: a gap): the format, its icon, its tooltip.
    pub fn buttons(t: &Strings) -> Vec<Option<(Format, &'static str, String)>> {
        let key = |k: char| if cfg!(target_os = "macos") { format!("⌘ {k}") } else { format!("Ctrl+{k}") };
        vec![
            Some((Format::Heading, "heading", t.notes_heading.to_owned())),
            Some((Format::Bold, "bold", format!("{} ({})", t.notes_bold, key('B')))),
            Some((Format::Italic, "italic", format!("{} ({})", t.notes_italic, key('I')))),
            Some((Format::Strike, "strike", t.notes_strike.to_owned())),
            Some((Format::Code, "code", t.notes_code.to_owned())),
            Some((Format::Link, "link", t.notes_link.to_owned())),
            None,
            Some((Format::Bullet, "list", t.notes_bullets.to_owned())),
            Some((Format::Numbered, "list-ordered", t.notes_numbered.to_owned())),
            Some((Format::Check, "list-check", t.notes_checklist.to_owned())),
            Some((Format::Quote, "quote", t.notes_quote.to_owned())),
            Some((Format::Rule, "rule", t.notes_rule.to_owned())),
            None,
            Some((Format::Table, "table", t.notes_table.to_owned())),
            Some((Format::Image, "image", t.notes_image.to_owned())),
            Some((Format::Attach, "paperclip", t.notes_attach.to_owned())),
        ]
    }
}

/// What a table's cell menu does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TableOp {
    RowBelow(usize),
    ColRight(usize),
    DeleteRow(usize),
    DeleteCol(usize),
}

/// Where the cell being edited goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum CellMove {
    Next,
    Prev,
    /// Return: the cell below, a row more after the last.
    Below,
    Down,
    Up,
    Out,
}

/// Where the cell edited went after a move: another cell, or out of the table to this character of
/// the note's text.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Moved {
    Cell(usize, usize),
    Out(usize),
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn local(ms: i64) -> chrono::DateTime<chrono::Local> {
    chrono::Local.timestamp_millis_opt(ms).single().unwrap_or_else(chrono::Local::now)
}

/// Claude's answer to a clean-up, once come (None inside: it couldn't answer).
pub type CleanAnswer = std::sync::Arc<std::sync::Mutex<Option<Option<String>>>>;

pub struct Notes {
    pub store: Store,
    /// Where they are saved; None when the file couldn't be read (it isn't overwritten then).
    path: Option<PathBuf>,
    /// Changed since this time and not saved yet.
    dirty: Option<Instant>,
    pub error: Option<String>,
    pub place: Place,
    pub selected: Option<Uuid>,
    pub search: String,
    /// The folder being renamed, its name as typed.
    pub rename: Option<(Uuid, String)>,
    /// The note shown rendered rather than as its Markdown.
    pub rendered: bool,
    /// A note being cleaned up by Claude: its id, its text as sent, the answer once come.
    pub cleaning: Option<(Uuid, String, CleanAnswer)>,
    /// The last note cleaned up: its id, its text before, its text after (to go back while unchanged).
    pub cleaned: Option<(Uuid, String, String)>,
    /// Claude couldn't clean up a note: when (said a moment).
    pub clean_failed: Option<Instant>,
    /// A file that couldn't be added, and when.
    pub notice: Option<(String, Instant)>,
    /// Bumped at each change, for the windows showing them.
    pub rev: u64,
}

impl Notes {
    pub fn with(store: Store, path: Option<PathBuf>, error: Option<String>) -> Self {
        Self { store, path, dirty: None, error, place: Place::Folder(None), selected: None, search: String::new(), rename: None, rendered: true, cleaning: None, cleaned: None, clean_failed: None, notice: None, rev: 0 }
    }

    pub fn load() -> Self {
        let path = config::config_dir().map(|d| d.join("notes.json"));
        let (store, path, error) = match config::load::<Store>(path.clone()) {
            Ok(store) => (store, path, None),
            Err(e) => (Store::default(), None, Some(format!("{e:#}"))),
        };
        let mut notes = Self::with(store, path, error);
        let limit = now_ms() - TRASH_DAYS * 24 * 3600 * 1000;
        let before = notes.store.notes.len();
        // Notes left empty (Ronnie closed while one was being started) and old ones in the bin.
        notes.drop_notes(|n| n.trashed.is_none_or(|at| at > limit) && (n.trashed.is_some() || !n.text.trim().is_empty()));
        let old = now_ms() - GONE_DAYS * 24 * 3600 * 1000;
        notes.store.gone.retain(|g| g.at > old);
        if notes.store.notes.len() != before {
            notes.dirty = Some(Instant::now());
        }
        notes.selected = notes.listed().first().map(|n| n.id);
        notes.sweep_files();
        notes
    }

    /// Writes the notes now if they changed.
    pub fn flush(&mut self) {
        if self.dirty.take().is_none() {
            return;
        }
        let Some(path) = &self.path else { return };
        self.error = config::save(path, &self.store).err().map(|e| format!("{e:#}"));
    }

    /// Writes them when they haven't changed for a second. Whether some are still to write.
    pub fn tick(&mut self) -> bool {
        if self.dirty.is_some_and(|at| at.elapsed() > Duration::from_secs(1)) {
            self.flush();
        }
        self.dirty.is_some()
    }

    pub fn changed(&mut self) {
        self.dirty.get_or_insert_with(Instant::now);
        self.rev += 1;
    }

    /// Whether the note `id` is there, not in the bin (or it can't be told: no note at all, perhaps
    /// not read).
    pub fn alive(&self, id: Uuid) -> bool {
        self.store.notes.is_empty() || self.note(id).is_some_and(|n| n.trashed.is_none())
    }

    pub fn note(&self, id: Uuid) -> Option<&Note> {
        self.store.notes.iter().find(|n| n.id == id)
    }

    pub fn note_mut(&mut self, id: Uuid) -> Option<&mut Note> {
        self.store.notes.iter_mut().find(|n| n.id == id)
    }

    /// A note's text typed: kept, its date changed.
    pub fn set_note_text(&mut self, id: Uuid, text: &str) {
        let Some(note) = self.note_mut(id).filter(|n| n.text != text) else { return };
        note.text = text.to_owned();
        note.updated = now_ms();
        self.changed();
    }

    pub fn folders(&self) -> Vec<&Folder> {
        let mut folders: Vec<&Folder> = self.store.folders.iter().filter(|f| !f.deleted).collect();
        folders.sort_by_key(|f| f.name.to_lowercase());
        folders
    }

    pub fn place_name(&self, place: Place, t: &Strings) -> String {
        match place {
            Place::Trash => t.notes_trash.to_owned(),
            Place::Folder(None) => t.notes_default.to_owned(),
            Place::Folder(Some(id)) => self.folder_paths().into_iter().find(|(f, _)| *f == id).map(|(_, p)| p).unwrap_or_default(),
        }
    }

    /// The folders in `parent`, by name.
    pub fn children(&self, parent: Option<Uuid>) -> Vec<&Folder> {
        self.folders().into_iter().filter(|f| f.parent == parent).collect()
    }

    /// The folders in `id`, and theirs, and so on.
    pub fn descendants(&self, id: Uuid) -> Vec<Uuid> {
        let mut out = vec![id];
        let mut k = 0;
        while k < out.len() {
            let parent = out[k];
            out.extend(self.store.folders.iter().filter(|f| !f.deleted && f.parent == Some(parent)).map(|f| f.id));
            k += 1;
        }
        out
    }

    /// The notes in folder `id` and in its folders.
    pub fn count_in(&self, id: Uuid) -> usize {
        let inside = self.descendants(id);
        self.store.notes.iter().filter(|n| n.trashed.is_none() && n.folder.is_some_and(|f| inside.contains(&f))).count()
    }

    /// Every folder with its path ("Work › Clients"), in order.
    pub fn folder_paths(&self) -> Vec<(Uuid, String)> {
        let mut out = Vec::new();
        fn walk(notes: &Notes, parent: Option<Uuid>, prefix: &str, out: &mut Vec<(Uuid, String)>) {
            for f in notes.children(parent) {
                let path = if prefix.is_empty() { f.name.clone() } else { format!("{prefix} › {}", f.name) };
                out.push((f.id, path.clone()));
                walk(notes, Some(f.id), &path, out);
            }
        }
        walk(self, None, "", &mut out);
        out
    }

    /// The parent of folder `id`.
    pub fn parent_of(&self, id: Uuid) -> Option<Uuid> {
        self.store.folders.iter().find(|f| f.id == id).and_then(|f| f.parent)
    }

    /// The sidebar's rows: the folders at the top, the notes in no folder, and the bin when it holds
    /// something; with their counts.
    pub fn entries(&self, t: &Strings) -> Vec<(Entry, String, usize)> {
        let mut rows: Vec<(Entry, String, usize)> = self.children(None).into_iter().map(|f| (Entry::Place(Place::Folder(Some(f.id))), f.name.clone(), self.count_in(f.id))).collect();
        let mut loose: Vec<&Note> = self.store.notes.iter().filter(|n| n.trashed.is_none() && n.folder.is_none() && !n.text.trim().is_empty()).collect();
        loose.sort_by_key(|n| (std::cmp::Reverse(n.pinned), std::cmp::Reverse(n.updated)));
        rows.extend(loose.into_iter().map(|n| (Entry::Note(n.id), title_of(&n.text).unwrap_or(t.notes_new).to_owned(), 0)));
        let trashed = self.store.notes.iter().filter(|n| n.trashed.is_some()).count();
        if trashed > 0 || self.place == Place::Trash {
            rows.push((Entry::Place(Place::Trash), t.notes_trash.to_owned(), trashed));
        }
        rows
    }

    /// Whether a row of the sidebar is the one shown.
    pub fn entry_shown(&self, entry: Entry) -> bool {
        match entry {
            Entry::Place(place) => self.place == place,
            Entry::Note(id) => self.place == Place::Folder(None) && self.selected == Some(id),
        }
    }

    /// The folder's new name typed (Enter, or the field left): kept when not empty.
    pub fn finish_rename(&mut self, keep: bool) {
        let Some((id, name)) = self.rename.take() else { return };
        let name = name.trim().to_owned();
        if !keep {
            return;
        }
        if let Some(f) = self.store.folders.iter_mut().find(|f| f.id == id).filter(|f| !name.is_empty() && f.name != name) {
            f.name = name;
            f.updated = now_ms();
            self.changed();
        }
    }

    /// The notes the list shows: pinned first, then the latest changed. A search looks in every folder.
    pub fn listed(&self) -> Vec<&Note> {
        let query = self.search.trim().to_lowercase();
        let mut notes: Vec<&Note> = self
            .store
            .notes
            .iter()
            .filter(|n| match self.place {
                Place::Trash => n.trashed.is_some(),
                _ if !query.is_empty() => n.trashed.is_none(),
                Place::Folder(f) => n.trashed.is_none() && n.folder == f,
            })
            .filter(|n| query.is_empty() || n.text.to_lowercase().contains(&query))
            .collect();
        notes.sort_by_key(|n| (std::cmp::Reverse(n.pinned && self.place != Place::Trash), std::cmp::Reverse(n.updated)));
        notes
    }

    /// Selects `id`, dropping the note left if it was left empty.
    pub fn select(&mut self, id: Option<Uuid>) {
        if let Some(old) = self.selected.filter(|old| Some(*old) != id) {
            let before = self.store.notes.len();
            self.drop_notes(|n| n.id != old || n.trashed.is_some() || !n.text.trim().is_empty());
            if self.store.notes.len() != before {
                self.changed();
            }
        }
        self.selected = id;
        self.rev += 1;
    }

    /// A week's recap note (see `crate::recap`): `id` while it is there out of the bin, otherwise a new
    /// one in the top folder `folder_name` (made if need be). Its text made by `write` from the former
    /// one, and saved now.
    pub fn recap_note(&mut self, id: Option<Uuid>, folder_name: &str, write: impl FnOnce(&str) -> String) -> Uuid {
        let now = now_ms();
        let id = match id.filter(|id| self.note(*id).is_some_and(|n| n.trashed.is_none())) {
            Some(id) => id,
            None => {
                let folder = match self.store.folders.iter().find(|f| !f.deleted && f.parent.is_none() && f.name == folder_name) {
                    Some(f) => f.id,
                    None => {
                        let id = Uuid::new_v4();
                        self.store.folders.push(Folder { id, name: folder_name.to_owned(), parent: None, updated: now, deleted: false });
                        id
                    }
                };
                let id = Uuid::new_v4();
                self.store.notes.push(Note { id, folder: Some(folder), text: String::new(), created: now, updated: now, pinned: false, trashed: None });
                id
            }
        };
        if let Some(note) = self.note_mut(id) {
            note.text = write(&note.text);
            note.updated = now;
        }
        self.changed();
        self.flush();
        id
    }

    /// A new empty note in the folder shown, selected. Its id.
    pub fn new_note(&mut self) -> Uuid {
        let folder = match self.place {
            Place::Folder(f) => f,
            Place::Trash => None,
        };
        self.place = Place::Folder(folder);
        self.search.clear();
        let now = now_ms();
        let id = Uuid::new_v4();
        self.store.notes.push(Note { id, folder, text: String::new(), created: now, updated: now, pinned: false, trashed: None });
        self.select(Some(id));
        self.changed();
        id
    }

    /// A note given whole (by Claude, see `claude::NewNote`), in the folder of that name at the top (made
    /// when there is none; None: "Notes"), saved now. Its id.
    pub fn add(&mut self, text: &str, folder: Option<&str>) -> Uuid {
        let now = now_ms();
        let folder = folder.map(|name| {
            let found = self.store.folders.iter().find(|f| !f.deleted && f.parent.is_none() && f.name.to_lowercase() == name.to_lowercase()).map(|f| f.id);
            found.unwrap_or_else(|| {
                let id = Uuid::new_v4();
                self.store.folders.push(Folder { id, name: name.to_owned(), parent: None, updated: now, deleted: false });
                id
            })
        });
        let id = Uuid::new_v4();
        self.store.notes.push(Note { id, folder, text: text.to_owned(), created: now, updated: now, pinned: false, trashed: None });
        self.changed();
        self.flush();
        id
    }

    /// A note's text changed whole (by Claude, see `claude::NewNote`): replaced, or (`append`) the new
    /// text added at its end; saved now. Whether it was there (out of the bin).
    pub fn set_text(&mut self, id: Uuid, text: &str, append: bool) -> bool {
        let now = now_ms();
        let Some(note) = self.note_mut(id).filter(|n| n.trashed.is_none()) else { return false };
        note.text = if append { format!("{}\n\n{}", note.text.trim_end(), text) } else { text.to_owned() };
        note.updated = now;
        self.changed();
        self.flush();
        true
    }

    /// The note whose id starts with `prefix` (not in the bin), and its title.
    pub fn find(&self, prefix: &str) -> Option<(Uuid, String)> {
        let mut found = self.store.notes.iter().filter(|n| n.trashed.is_none() && n.id.to_string().starts_with(prefix));
        let note = found.next().filter(|_| found.next().is_none())?;
        Some((note.id, title_of(&note.text).unwrap_or_default().to_owned()))
    }

    /// The note `id` shown, in its folder, rendered.
    pub fn show(&mut self, id: Uuid) {
        let Some(folder) = self.note(id).map(|n| n.folder) else { return };
        self.place = Place::Folder(folder);
        self.search.clear();
        self.rendered = true;
        self.select(Some(id));
    }

    pub fn apply(&mut self, action: Action, t: &Strings) {
        let now = now_ms();
        match action {
            Action::Close => return self.flush(),
            Action::Select(id) => return self.select(Some(id)),
            Action::Place(place) => {
                self.place = place;
                self.search.clear();
                let first = self.listed().first().map(|n| n.id);
                return self.select(first);
            }
            Action::NewNote => {
                self.new_note();
                return;
            }
            Action::NewNoteIn(folder) => {
                self.place = Place::Folder(folder);
                self.new_note();
                return;
            }
            Action::Open(id) => {
                let folder = self.note(id).and_then(|n| n.folder);
                self.place = Place::Folder(folder);
                self.search.clear();
                return self.select(Some(id));
            }
            Action::Duplicate(id) => {
                let Some(note) = self.note(id) else { return };
                let mut text = note.text.clone();
                let title_end = text.find('\n').unwrap_or(text.len());
                if !text[..title_end].trim().is_empty() {
                    let end = text[..title_end].trim_end().len();
                    text.insert_str(end, &format!(" ({})", t.copy_suffix));
                }
                let copy = Note { id: Uuid::new_v4(), text, created: now, updated: now, pinned: false, trashed: None, ..note.clone() };
                let copy_id = copy.id;
                self.place = Place::Folder(copy.folder);
                self.search.clear();
                self.store.notes.push(copy);
                self.select(Some(copy_id));
            }
            Action::Pin(id, on) => {
                if let Some(n) = self.note_mut(id) {
                    n.pinned = on;
                    n.updated = now;
                }
            }
            Action::Move(id, folder) => {
                if let Some(n) = self.note_mut(id) {
                    n.folder = folder;
                    n.trashed = None;
                    n.updated = now;
                }
            }
            Action::Trash(id) => {
                if self.selected == Some(id) {
                    let next = self.listed().into_iter().map(|n| n.id).find(|n| *n != id);
                    self.selected = next;
                }
                if let Some(n) = self.note_mut(id) {
                    n.trashed = Some(now);
                    n.pinned = false;
                    n.updated = now;
                }
            }
            Action::Restore(id) => {
                let alive: Vec<Uuid> = self.folders().iter().map(|f| f.id).collect();
                if let Some(n) = self.note_mut(id) {
                    n.trashed = None;
                    n.folder = n.folder.filter(|f| alive.contains(f));
                    n.updated = now;
                }
            }
            Action::Purge(id) => {
                self.drop_notes(|n| n.id != id);
                if self.selected == Some(id) {
                    self.selected = None;
                }
                self.sweep_files();
            }
            Action::EmptyTrash => {
                self.drop_notes(|n| n.trashed.is_none());
                if self.place == Place::Trash {
                    self.place = Place::Folder(None);
                    self.selected = self.listed().first().map(|n| n.id);
                }
                self.sweep_files();
            }
            Action::NewFolder | Action::NewSubfolder(_) => {
                let parent = if let Action::NewSubfolder(p) = action { p } else { None };
                let names: Vec<String> = self.children(parent).iter().map(|f| f.name.to_lowercase()).collect();
                let name = (1..).map(|k| if k == 1 { t.notes_new_folder.to_owned() } else { format!("{} {k}", t.notes_new_folder) }).find(|n| !names.contains(&n.to_lowercase())).unwrap_or_default();
                let id = Uuid::new_v4();
                self.store.folders.push(Folder { id, name: name.clone(), parent, updated: now, deleted: false });
                self.rename = Some((id, name));
                // At the top: named in the sidebar, and shown. Inside a folder: named in its list.
                if parent.is_none() {
                    self.apply(Action::Place(Place::Folder(Some(id))), t);
                } else {
                    self.place = Place::Folder(parent);
                    self.search.clear();
                }
            }
            Action::RenameFolder(id) => {
                if let Some(f) = self.store.folders.iter().find(|f| f.id == id) {
                    self.rename = Some((id, f.name.clone()));
                }
                self.rev += 1;
                return;
            }
            Action::DeleteFolder(id) => {
                // Its notes (and those of its folders) go to the bin, as in macOS Notes.
                let gone = self.descendants(id);
                let parent = self.parent_of(id);
                for n in self.store.notes.iter_mut().filter(|n| n.folder.is_some_and(|f| gone.contains(&f)) && n.trashed.is_none()) {
                    n.trashed = Some(now);
                    n.pinned = false;
                    n.updated = now;
                }
                for f in self.store.folders.iter_mut().filter(|f| gone.contains(&f.id)) {
                    f.deleted = true;
                    f.updated = now;
                }
                if matches!(self.place, Place::Folder(Some(f)) if gone.contains(&f)) {
                    self.apply(Action::Place(Place::Folder(parent)), t);
                }
            }
        }
        self.changed();
    }

    /// Claude's clean-up asked for the note `id` (its text sent to Claude Code in the background).
    pub fn clean(&mut self, id: Uuid, prompt: &str, waker: crate::waker::Waker) {
        let Some(text) = self.note(id).map(|n| n.text.clone()).filter(|t| !t.trim().is_empty()) else { return };
        if self.cleaning.is_some() {
            return;
        }
        let answer: CleanAnswer = Default::default();
        self.cleaning = Some((id, text.clone(), answer.clone()));
        self.clean_failed = None;
        let prompt = format!("{prompt}\n\n{text}");
        std::thread::spawn(move || {
            let clean = crate::recap::ask_claude(&prompt);
            if let Ok(mut a) = answer.lock() {
                *a = Some(clean);
            }
            waker.request_repaint();
        });
    }

    /// Claude's clean-up come back: put in place of the note's text unless it changed meanwhile.
    /// Whether the note changed.
    pub fn poll_clean(&mut self) -> bool {
        let Some((note_id, sent, answer)) = &self.cleaning else { return false };
        let Some(got) = answer.lock().ok().and_then(|mut a| a.take()) else { return false };
        let (note_id, sent) = (*note_id, sent.clone());
        self.cleaning = None;
        self.rev += 1;
        match got.map(|s| md::unfenced(&s)).filter(|s| !s.trim().is_empty()) {
            Some(clean) => {
                if let Some(note) = self.note_mut(note_id).filter(|n| n.text == sent) {
                    note.text = clean.clone();
                    note.updated = now_ms();
                    self.cleaned = Some((note_id, sent, clean));
                    self.changed();
                    return true;
                }
            }
            None => self.clean_failed = Some(Instant::now()),
        }
        false
    }

    /// The text before Claude's clean-up, back (while the note wasn't changed since).
    pub fn undo_clean(&mut self, id: Uuid) -> bool {
        let Some((cleaned_id, before, after)) = self.cleaned.clone() else { return false };
        if cleaned_id != id || self.note(id).is_none_or(|n| n.text != after) {
            return false;
        }
        self.cleaned = None;
        if let Some(note) = self.note_mut(id) {
            note.text = before;
            note.updated = now_ms();
        }
        self.changed();
        true
    }

    /// Whether the clean-up of `id` can be undone.
    pub fn can_undo_clean(&self, id: Uuid) -> bool {
        self.cleaned.as_ref().is_some_and(|(n, _, after)| *n == id && self.note(id).is_some_and(|note| note.text == *after))
    }

    pub fn notify(&mut self, message: String) {
        self.notice = Some((message, Instant::now()));
        self.rev += 1;
    }

    /// Keeps the notes `keep` says, the others deleted for good (a mark of each kept for the sync).
    fn drop_notes(&mut self, keep: impl Fn(&Note) -> bool) {
        let at = now_ms();
        let gone: Vec<Gone> = self.store.notes.iter().filter(|n| !keep(n)).map(|n| Gone { id: n.id, at: at.max(n.updated + 1) }).collect();
        self.store.notes.retain(|n| keep(n));
        self.store.gone.extend(gone);
    }

    /// Deletes the files kept with the notes that no note links to any more (their notes deleted for good).
    fn sweep_files(&self) {
        if self.path.is_none() {
            return;
        }
        let Some(dir) = config::config_dir().map(|d| d.join(FILES_DIR)) else { return };
        let Ok(entries) = std::fs::read_dir(&dir) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type().is_ok_and(|t| t.is_file()) && !self.store.notes.iter().any(|n| n.text.contains(&name)) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

impl Drop for Notes {
    fn drop(&mut self) {
        self.flush();
    }
}

// The tables' cells, changed in a note's text (rows count without the |---| line, the headings 0).

/// The text of a table's cell.
pub fn cell_text(text: &str, table: usize, row: usize, col: usize) -> String {
    md::table_cells(text, table).and_then(|(_, lines)| lines.get(md::line_of(row))?.get(col).cloned()).unwrap_or_default()
}

/// Writes a cell's text in the text's table.
pub fn set_cell(text: &mut String, table: usize, row: usize, col: usize, value: &str) -> bool {
    let value = value.replace(['\n', '\r'], " ").replace("\\|", "|").replace('|', "\\|");
    rewrite(text, table, |lines| {
        if let Some(line) = lines.get_mut(md::line_of(row)) {
            if line.len() <= col {
                line.resize(col + 1, String::new());
            }
            line[col] = value.trim().to_owned();
        }
    })
}

/// Changes the text's `table`-th table, its lines' cells given to `edit` (the |---| line second).
/// Whether the text changed.
pub fn rewrite(text: &mut String, table: usize, edit: impl FnOnce(&mut Vec<Vec<String>>)) -> bool {
    let Some((range, mut lines)) = md::table_cells(text, table) else { return false };
    edit(&mut lines);
    let cols = lines.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let rows: Vec<String> = lines
        .iter()
        .enumerate()
        .map(|(k, cells)| {
            let cells: Vec<String> = (0..cols).map(|j| cells.get(j).filter(|c| k != 1 || !c.is_empty()).cloned().unwrap_or_else(|| if k == 1 { "---".into() } else { String::new() })).collect();
            format!("| {} |", cells.join(" | "))
        })
        .collect();
    let new = rows.join("\n");
    if text[range.clone()] == new {
        return false;
    }
    text.replace_range(range, &new);
    true
}

/// A row or a column added or deleted from a cell's menu (or the toolbar). `editing`: the cell being
/// edited. Returns the cell to edit after (None: none, the one edited was deleted), or Err when
/// nothing was done.
pub fn table_op(text: &mut String, table: usize, op: TableOp, editing: Option<(usize, usize)>) -> Result<Option<(usize, usize)>, ()> {
    let Some((_, lines)) = md::table_cells(text, table) else { return Err(()) };
    let cols = lines.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let rows = lines.len().saturating_sub(1).max(1);
    match op {
        TableOp::RowBelow(row) => {
            rewrite(text, table, |lines| lines.insert(md::line_of(row) + if row == 0 { 2 } else { 1 }, vec![String::new(); cols]));
            Ok(Some((row + 1, editing.map_or(0, |(_, c)| c))))
        }
        TableOp::ColRight(col) => {
            rewrite(text, table, |lines| {
                for (k, line) in lines.iter_mut().enumerate() {
                    line.resize(line.len().max(col + 1), String::new());
                    line.insert(col + 1, if k == 1 { "---".into() } else { String::new() });
                }
            });
            Ok(Some((editing.map_or(0, |(r, _)| r), col + 1)))
        }
        TableOp::DeleteRow(row) if row > 0 && row <= rows => {
            rewrite(text, table, |lines| {
                lines.remove(md::line_of(row));
            });
            Ok(None)
        }
        TableOp::DeleteCol(col) if cols > 1 => {
            rewrite(text, table, |lines| {
                for line in lines.iter_mut().filter(|l| l.len() > col) {
                    line.remove(col);
                }
            });
            Ok(None)
        }
        _ => Err(()),
    }
}

/// Moves the cell edited (`table`, `row`, `col`), or out of the table into the note's text (above or
/// below it, a line made when there is none).
pub fn move_cell(text: &mut String, table: usize, row: usize, col: usize, moved: CellMove) -> Option<Moved> {
    let (range, lines) = md::table_cells(text, table)?;
    let cols = lines.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let rows = lines.len().saturating_sub(1).max(1);
    let target = match moved {
        CellMove::Next if col + 1 < cols => (row, col + 1),
        CellMove::Next | CellMove::Below if row + 1 >= rows => {
            let _ = table_op(text, table, TableOp::RowBelow(row), Some((row, col)));
            (row + 1, if moved == CellMove::Next { 0 } else { col })
        }
        CellMove::Next => (row + 1, 0),
        CellMove::Below => (row + 1, col),
        CellMove::Prev if col > 0 => (row, col - 1),
        CellMove::Prev if row > 0 => (row - 1, cols - 1),
        CellMove::Prev => (row, col),
        CellMove::Down if row + 1 < rows => (row + 1, col),
        CellMove::Up if row > 0 => (row - 1, col),
        CellMove::Up => return Some(Moved::Out(leave_table(text, range, true))),
        CellMove::Down | CellMove::Out => return Some(Moved::Out(leave_table(text, range, false))),
    };
    Some(Moved::Cell(target.0, target.1))
}

/// Out of a table: the character on the line above it or below it (one is made when there is none).
fn leave_table(text: &mut String, table: Range<usize>, above: bool) -> usize {
    if above {
        if table.start == 0 {
            text.insert(0, '\n');
            0
        } else {
            text[..table.start - 1].chars().count()
        }
    } else {
        if table.end >= text.len() {
            text.push('\n');
        }
        text[..table.end + 1].chars().count()
    }
}

#[cfg(test)]
mod tests {
    use super::md::*;
    use super::*;

    #[test]
    fn notes_given_whole() {
        let mut notes = Notes::with(Store::default(), None, None);
        let a = notes.add("# A", Some("Bureau"));
        let b = notes.add("# B", Some("bureau"));
        let c = notes.add("# C", None);
        assert_eq!(notes.folders().len(), 1);
        assert_eq!(notes.note(a).unwrap().folder, notes.note(b).unwrap().folder);
        assert!(notes.note(a).unwrap().folder.is_some() && notes.note(c).unwrap().folder.is_none());
        notes.show(b);
        assert_eq!(notes.selected, Some(b));
    }

    #[test]
    fn titles_and_previews() {
        assert_eq!(title_of("\n  # Courses \n- [ ] pain\n- lait"), Some("Courses"));
        assert_eq!(preview_of("# Courses\n\n- [ ] **pain** frais"), Some("pain frais".to_owned()));
        assert_eq!(title_of("  \n "), None);
        assert_eq!(preview_of("Seule ligne"), None);
    }

    #[test]
    fn list_marks() {
        assert_eq!(list_marker("- [ ] a"), (6, Some(false)));
        assert_eq!(list_marker("* [x] a"), (6, Some(true)));
        assert_eq!(list_marker("- [ ]"), (5, Some(false)));
        assert_eq!(list_marker("- a"), (2, None));
        assert_eq!(list_marker("12. a"), (4, None));
        assert_eq!(list_marker("-a"), (0, None));
        assert_eq!(heading("## Titre"), Some(2));
        assert_eq!(heading("#hashtag"), None);
    }

    #[test]
    fn return_continues_lists() {
        let mut text = "- [x] pain\n".to_owned();
        assert_eq!(continue_list(&mut text, 11), Some(17));
        assert_eq!(text, "- [x] pain\n- [ ] ");
        let mut text = "  3. trois\nsuite".to_owned();
        assert_eq!(continue_list(&mut text, 11), Some(16));
        assert_eq!(text, "  3. trois\n  4. suite");
        let mut text = "- a\n- \n".to_owned();
        assert_eq!(continue_list(&mut text, 7), Some(4));
        assert_eq!(text, "- a\n");
        let mut text = "plain\n".to_owned();
        assert_eq!(continue_list(&mut text, 6), None);
    }

    #[test]
    fn claude_fence_taken_off() {
        assert_eq!(unfenced("```markdown\n# Titre\n\n- a\n```"), "# Titre\n\n- a");
        assert_eq!(unfenced("  # Titre\n\n```rust\nfn a() {}\n```\n"), "# Titre\n\n```rust\nfn a() {}\n```");
    }

    #[test]
    fn toolbar_prefixes() {
        let mut text = "> cité".to_owned();
        toggle_prefix(&mut text, 2, Prefix::Numbered);
        assert_eq!(text, "1. cité");
        toggle_prefix(&mut text, 2, Prefix::Quote);
        assert_eq!(text, "> cité");
        toggle_prefix(&mut text, 2, Prefix::Quote);
        assert_eq!(text, "cité");
        let mut text = "Titre\nligne".to_owned();
        assert_eq!(toggle_prefix(&mut text, 8, Prefix::Check), 14);
        assert_eq!(text, "Titre\n- [ ] ligne");
        assert_eq!(toggle_prefix(&mut text, 14, Prefix::Bullet), 10);
        assert_eq!(text, "Titre\n- ligne");
        toggle_prefix(&mut text, 10, Prefix::Bullet);
        assert_eq!(text, "Titre\nligne");
        for expected in ["# ligne", "## ligne", "### ligne", "ligne"] {
            toggle_prefix(&mut text, 7, Prefix::Heading);
            assert_eq!(&text[6..], expected);
        }
    }

    #[test]
    fn tables() {
        let text = "Titre\n| a | b |\n|---|:-:|\n| 1 |  |\nfin";
        let roles: Vec<Role> = structure(text).iter().map(|l| l.role).collect();
        assert_eq!(roles, [Role::Text, Role::Table, Role::Separator, Role::Table, Role::Text]);
        let row = structure(text)[3].clone();
        let cells: Vec<&str> = cells_of(text, row.start..row.end).into_iter().map(|(_, c)| &text[c]).collect();
        assert_eq!(cells, ["1", ""]);
        let mut text = text.to_owned();
        assert_eq!(next_cell(&mut text, 8, false), Some(12..13));
        assert_eq!(next_cell(&mut text, 12, false), Some(28..29));
        let end = text.find("|  |").unwrap() + 2;
        let c = text[..end].chars().count();
        let new = next_cell(&mut text, c, false).unwrap();
        assert!(text.ends_with("|  |\n|  |  |\nfin"), "{text}");
        assert_eq!(new.start, text.find("|  |  |\nfin").unwrap() + 2);
        assert_eq!(next_cell(&mut text, 12, true), Some(8..9));
        let mut text = "Note\n".to_owned();
        let sel = table(&mut text, 5, "Col {n}");
        assert_eq!(&text[sel.clone()], "Col 1");
        assert!(text.starts_with("Note\n| Col 1 | Col 2 | Col 3 |\n| --- | --- | --- |\n|  |  |  |\n"), "{text}");
        table(&mut text, sel.start, "Col {n}");
        assert_eq!(text.matches("|  |  |  |").count(), 3);
    }

    #[test]
    fn table_cells_in_place() {
        let text = "x\n| a | b |\n|---|---|\n| 1 | 2 |\n\n| c |\n|---|\n";
        assert_eq!(cell_at(text, text.find('b').unwrap()), Some((0, 0, 1)));
        assert_eq!(cell_at(text, text.find('2').unwrap()), Some((0, 1, 1)));
        assert_eq!(cell_at(text, text.find('c').unwrap()), Some((1, 0, 0)));
        assert_eq!(cell_at(text, 0), None);
        let (range, cells) = table_cells(text, 0).unwrap();
        assert_eq!(&text[range], "| a | b |\n|---|---|\n| 1 | 2 |");
        assert_eq!(cells, [vec!["a", "b"], vec!["---", "---"], vec!["1", "2"]]);
        // Edited in place: a cell, a row more, a cell moved past the last one, out of the table.
        let mut text = text.to_owned();
        assert!(set_cell(&mut text, 0, 1, 1, "deux | 2"));
        assert!(text.contains("| 1 | deux \\| 2 |"), "{text}");
        assert_eq!(table_op(&mut text, 0, TableOp::RowBelow(1), Some((1, 1))), Ok(Some((2, 1))));
        assert_eq!(table_cells(&text, 0).unwrap().1.len(), 4);
        assert_eq!(move_cell(&mut text, 0, 2, 1, CellMove::Next), Some(Moved::Cell(3, 0)));
        assert_eq!(table_cells(&text, 0).unwrap().1.len(), 5);
        assert!(matches!(move_cell(&mut text, 0, 0, 0, CellMove::Up), Some(Moved::Out(1))));
        assert_eq!(table_op(&mut text, 1, TableOp::DeleteCol(0), None), Err(()));
    }

    #[test]
    fn wrapping_and_links() {
        let mut text = "un mot ici".to_owned();
        assert_eq!(wrap(&mut text, 3..7, "**"), 5..8);
        assert_eq!(text, "un **mot** ici");
        assert_eq!(wrap(&mut text, 5..8, "**"), 3..6);
        assert_eq!(text, "un mot ici");
        assert_eq!(wrap(&mut text, 6..6, "*"), 7..7);
        assert_eq!(text, "un mot** ici");
        let mut text = "voir ici".to_owned();
        let sel = link(&mut text, 5..8, "lien");
        assert_eq!(text, "voir [ici](https://)");
        assert_eq!(&text[sel], "https://");
        let mut text = "a\nb".to_owned();
        assert_eq!(insert_block(&mut text, 0, "---"), (2, 6));
        assert_eq!(text, "a\n---\nb");
        let mut text = "a\nb\nc".to_owned();
        assert_eq!(prefix_lines(&mut text, 0..3, Prefix::Check), 0..15);
        assert_eq!(text, "- [ ] a\n- [ ] b\nc");
    }

    #[test]
    fn links_and_images() {
        assert_eq!(md_link("[doc](notes-files/ab-doc.pdf) suite"), Some((1, 3, 25, "notes-files/ab-doc.pdf")));
        assert_eq!(image_src(" ![chat](notes-files/12-chat.png) "), Some("notes-files/12-chat.png"));
        assert_eq!(image_src("![chat](a.png) et texte"), None);
        assert_eq!(md_link("[](x)"), None);
        assert!(resolve("notes-files/../config.json").is_none());
        assert!(resolve("notes-files/a/b").is_none());
        assert_eq!(markdown_for("mon [fichier].pdf", "12-mon--fichier-.pdf"), "[mon fichier.pdf](notes-files/12-mon--fichier-.pdf)");
        assert!(store_name("le chat (2).png").ends_with("-le-chat--2-.png"));
    }

    #[test]
    fn folders_in_folders() {
        let folder = |name: &str, parent: Option<Uuid>| Folder { id: Uuid::new_v4(), name: name.into(), parent, updated: 0, deleted: false };
        let work = folder("Work", None);
        let clients = folder("Clients", Some(work.id));
        let acme = folder("Acme", Some(clients.id));
        let home = folder("Home", None);
        let note = |text: &str, folder: Option<Uuid>| Note { id: Uuid::new_v4(), folder, text: text.into(), created: 0, updated: 0, pinned: false, trashed: None };
        let store = Store { folders: vec![work.clone(), clients.clone(), acme.clone(), home.clone()], notes: vec![note("a", Some(acme.id)), note("b", Some(work.id)), note("Loose", None)], gone: Vec::new() };
        let notes = Notes::with(store, None, None);
        assert_eq!(notes.folder_paths().into_iter().map(|(_, p)| p).collect::<Vec<_>>(), ["Home", "Work", "Work › Clients", "Work › Clients › Acme"]);
        assert_eq!(notes.count_in(work.id), 2);
        assert_eq!(notes.descendants(clients.id), [clients.id, acme.id]);
        let t = &crate::i18n::FR;
        let rows: Vec<String> = notes.entries(t).into_iter().map(|(_, n, _)| n).collect();
        assert_eq!(rows, ["Home", "Work", "Loose"]);
    }
}
