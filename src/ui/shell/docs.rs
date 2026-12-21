//! Files of this computer opened in a local tab, beside its terminals (as VS Code): a strip over the
//! panes (« Terminaux · main.rs × »), and the file shown in their place in the code editor, with its
//! header (save, search, go to line, close), the search and replace bar, the go-to bar, the banners
//! (changed elsewhere, error), nano's key hints and the status bar. See app/editor.rs and
//! app/workspace.rs for egui's.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{AnyElement, ClickEvent, Context, Entity, FontWeight, MouseButton, Subscription, Window, div, prelude::*, px};

use super::{Shell, with_alpha_hsla};
use crate::codetext::{self, Syntax};
use crate::ui::Look;
use crate::ui::code::{CodeEditor, CodeEvent, EditOp};
use crate::ui::colors::Glass;
use crate::ui::field::{Field, FieldEvent};
use crate::ui::icons::icon;
use crate::ui::noteedit::{NoteEditor, NoteEvent};

/// The search bar of a file.
struct Find {
    query: Entity<Field>,
    replace: Entity<Field>,
    case: bool,
    show_replace: bool,
    /// Byte ranges of the matches, and the one picked.
    matches: Vec<std::ops::Range<usize>>,
    current: Option<usize>,
    _subs: [Subscription; 2],
}

/// A file opened in a tab.
pub(super) struct Doc {
    pub path: PathBuf,
    pub name: String,
    pub(super) editor: Entity<CodeEditor>,
    /// The text as last read or saved.
    saved: String,
    pub dirty: bool,
    crlf: bool,
    bom: bool,
    mtime: Option<i64>,
    /// Couldn't be read: why (the editor is empty).
    failed: Option<String>,
    /// Changed elsewhere since read: overwrite or reload?
    conflict: bool,
    error: Option<String>,
    message: Option<(String, Instant)>,
    find: Option<Find>,
    goto: Option<(Entity<Field>, Subscription)>,
    /// « Save the changes? » before closing.
    pub confirm_close: bool,
    /// A file of the tab's server (read and written through its file manager), not of this computer.
    pub remote: bool,
    /// The server hasn't sent it yet.
    loading: bool,
    /// The line to show once it has.
    reveal: Option<usize>,
    /// Closed once the server has written it (« save » in the closing question).
    close_when_saved: bool,
    /// A Markdown file shown rendered (edited as the notes are), its text kept the same as the code
    /// editor's; None: shown as text.
    rendered: Option<(Entity<NoteEditor>, Subscription)>,
    _sub: Subscription,
}

impl Doc {
    fn editor_focus(&self, cx: &gpui::App) -> gpui::FocusHandle {
        match &self.rendered {
            Some((note, _)) => note.read(cx).focus.clone(),
            None => self.editor.read(cx).focus.clone(),
        }
    }

    /// The text replaced in the code editor (read again): the rendered view too.
    fn rendered_follows(&self, text: &str, cx: &mut gpui::App) {
        if let Some((note, _)) = &self.rendered {
            note.update(cx, |n, cx| {
                if n.text() != text {
                    n.set_text(text.to_owned(), false, cx);
                }
            });
        }
    }
}

/// A Markdown file: shown rendered when opened.
fn is_markdown(name: &str) -> bool {
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "md" | "markdown" | "mdown" | "mkd")
}

/// What the strip or a file's header asks.
#[derive(Clone, Copy)]
enum DocAction {
    Terminals,
    /// An SSH tab's file manager.
    Files,
    Show(usize),
    Close(usize),
}

impl Shell {
    /// Opens `path` in the local tab shown (a new one when the tab shown isn't local), or shows it when
    /// already open. Documents of other programs open with them.
    pub(super) fn open_doc(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if crate::openwith::is_binary(path) {
            crate::openwith::open(path);
            return;
        }
        let local = self.tabs.get(self.active).is_some_and(|t| t.ssh.is_none() && t.db.is_none());
        if !local {
            self.new_tab_in(path.parent().map(Path::to_path_buf), cx);
        }
        self.open_doc_in(self.active, path, window, cx);
    }

    /// Opens `path` (of this computer) among the files of tab `index`, beside its terminal.
    pub(super) fn open_doc_in(&mut self, index: usize, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if crate::openwith::is_binary(path) {
            crate::openwith::open(path);
            return;
        }
        let Some(tab) = self.tabs.get_mut(index) else { return };
        let k = match tab.docs.iter().position(|d| d.path == path && !d.remote) {
            Some(k) => k,
            None => {
                let doc = self.load_doc(path, window, cx);
                let tab = &mut self.tabs[index];
                tab.docs.push(doc);
                tab.docs.len() - 1
            }
        };
        let tab = &mut self.tabs[index];
        tab.doc = Some(k);
        tab.show_diff = false;
        let focus = tab.docs[k].editor_focus(cx);
        window.focus(&focus);
        cx.notify();
    }

    fn load_doc(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> Doc {
        let t = self.config.settings.language.strings();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
        let read = codetext::read_local(path, t).and_then(|(bytes, mtime)| codetext::decode(&bytes, t).map(|d| (d, mtime)));
        let (text, crlf, bom, mtime, failed) = match read {
            Ok(((text, crlf, bom), mtime)) => (text, crlf, bom, mtime, None),
            Err(e) => (String::new(), false, false, None, Some(e)),
        };
        self.make_doc(path, name, text, crlf, bom, mtime, failed, window, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn make_doc(&mut self, path: &Path, name: String, text: String, crlf: bool, bom: bool, mtime: Option<i64>, failed: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Doc {
        let lang = Syntax::detect(&name);
        let indent = codetext::detect_indent(&text, lang);
        let editor = cx.new(|cx| CodeEditor::new(text.clone(), lang, indent, cx));
        let key = path.to_path_buf();
        let sub = cx.subscribe_in(&editor, window, move |this, editor, ev: &CodeEvent, _, cx| {
            if let CodeEvent::Menu(at) = ev {
                let t = this.config.settings.language.strings();
                let mac = cfg!(target_os = "macos");
                let k = |c: char| if mac { format!("⌘ {c}") } else { format!("Ctrl+{c}") };
                let has = !editor.read(cx).selection().is_empty();
                let item = |label: &str, hint: String, enabled: bool, op: EditOp| super::panebar::Entry::Item { label: label.to_owned(), hint, enabled, action: super::panebar::PaneAction::DocEdit(op), checked: None, mono: false };
                let entries = vec![
                    item(t.cut, k('X'), has, EditOp::Cut),
                    item(t.copy, k('C'), has, EditOp::Copy),
                    item(t.paste, k('V'), true, EditOp::Paste),
                    super::panebar::Entry::Separator,
                    item(t.select_all, k('A'), true, EditOp::SelectAll),
                ];
                this.menu = Some(super::panebar::Menu::new(*at, entries));
                cx.notify();
                return;
            }
            let text = editor.read(cx).text().to_owned();
            if let Some(doc) = this.doc_mut(&key) {
                doc.dirty = text != doc.saved;
                doc.conflict &= doc.dirty;
            }
            this.refresh_matches(&key, cx);
            cx.notify();
        });
        let rendered = is_markdown(&name).then(|| self.rendered_view(path, &text, window, cx));
        Doc { path: path.to_path_buf(), name, editor, saved: text, dirty: false, crlf, bom, mtime, failed, conflict: false, error: None, message: None, find: None, goto: None, confirm_close: false, remote: false, loading: false, reveal: None, close_when_saved: false, rendered, _sub: sub }
    }

    /// The rendered view of Markdown file `path`: what is changed there goes to the code editor (which
    /// is saved); its links open (web pages; the files beside it, here).
    fn rendered_view(&mut self, path: &Path, text: &str, window: &mut Window, cx: &mut Context<Self>) -> (Entity<NoteEditor>, Subscription) {
        let t = self.config.settings.language.strings();
        let base = path.parent().map(Path::to_path_buf);
        let note = cx.new(|cx| {
            let mut e = NoteEditor::new(cx);
            e.titled = false;
            e.image_missing = t.notes_image_missing.into();
            e.base_dir = base;
            e.set_text(text.to_owned(), false, cx);
            e
        });
        let key = path.to_path_buf();
        let sub = cx.subscribe_in(&note, window, move |this, note, ev: &NoteEvent, window, cx| match ev {
            NoteEvent::Changed => {
                let text = note.read(cx).text().to_owned();
                let Some(doc) = this.doc_mut(&key) else { return };
                doc.dirty = text != doc.saved;
                doc.conflict &= doc.dirty;
                let editor = doc.editor.clone();
                editor.update(cx, |e, cx| {
                    if e.text() != text {
                        e.set_text(text, cx);
                    }
                });
                this.refresh_matches(&key, cx);
                cx.notify();
            }
            NoteEvent::Open(url) => this.open_doc_link(&key, url, window, cx),
            _ => {}
        });
        (note, sub)
    }

    /// A link of a Markdown file shown rendered: a web page in the browser, a file beside it here.
    fn open_doc_link(&mut self, from: &Path, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:") {
            crate::terminal::links::open(url);
            return;
        }
        if self.doc_mut(from).is_none_or(|d| d.remote) {
            return;
        }
        let target = url.split('#').next().unwrap_or_default().replace("%20", " ");
        if target.is_empty() || target.contains("://") {
            return;
        }
        let target = PathBuf::from(target);
        let target = if target.is_absolute() { target } else { from.parent().map_or(target.clone(), |d| d.join(&target)) };
        if target.is_file() {
            self.open_doc(&target, window, cx);
        } else if target.is_dir() {
            crate::openwith::open(&target);
        }
    }

    /// A Markdown file shown as text, or rendered again.
    fn toggle_rendered(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc_mut(path) else { return };
        if doc.rendered.take().is_none() {
            let text = doc.editor.read(cx).text().to_owned();
            let remote = doc.remote;
            let view = self.rendered_view(path, &text, window, cx);
            if remote {
                view.0.update(cx, |n, _| n.base_dir = None);
            }
            let Some(doc) = self.doc_mut(path) else { return };
            doc.rendered = Some(view);
        }
        if let Some(doc) = self.doc_mut(path) {
            let focus = doc.editor_focus(cx);
            window.focus(&focus);
        }
        cx.notify();
    }

    /// The file shown in front as text (to search it, go to a line).
    fn shown_doc_as_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.shown_doc_path()
            && self.doc_mut(&path).is_some_and(|d| d.rendered.is_some())
        {
            self.toggle_rendered(&path, window, cx);
        }
    }

    /// Opens `path` of the server of SSH tab `index` among its files (read through its file manager,
    /// which asked for it already), at `line` once there.
    pub(super) fn open_remote_doc(&mut self, index: usize, path: &str, name: &str, line: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else { return };
        let key = PathBuf::from(path);
        let k = match tab.docs.iter().position(|d| d.path == key && d.remote) {
            Some(k) => {
                if let Some(line) = line {
                    let doc = &self.tabs[index].docs[k];
                    doc.editor.update(cx, |e, cx| e.go_to_line(line, cx));
                }
                k
            }
            None => {
                // Read already asked: an empty file loading, its text set when it comes.
                let mut doc = self.make_doc(&key, name.to_owned(), String::new(), false, false, None, None, window, cx);
                (doc.remote, doc.loading, doc.reveal) = (true, true, line);
                if let Some((note, _)) = &doc.rendered {
                    note.update(cx, |n, _| n.base_dir = None);
                }
                let tab = &mut self.tabs[index];
                tab.docs.push(doc);
                tab.docs.len() - 1
            }
        };
        let tab = &mut self.tabs[index];
        tab.doc = Some(k);
        tab.show_diff = false;
        let focus = tab.docs[k].editor_focus(cx);
        window.focus(&focus);
        cx.notify();
    }

    /// The line `line` of local file `path`, shown.
    pub(super) fn doc_go_to(&mut self, path: &Path, line: usize, cx: &mut Context<Self>) {
        if let Some(doc) = self.tabs.iter_mut().flat_map(|t| t.docs.iter_mut()).find(|d| d.path == path && !d.remote) {
            // A line of a Markdown file: shown as text.
            doc.rendered = None;
            doc.editor.update(cx, |e, cx| e.go_to_line(line, cx));
        }
    }

    /// What the server of tab `index` sent about one of its files open there: read, written.
    pub(super) fn remote_doc_event(&mut self, index: usize, event: crate::sftp::Event, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(tab) = self.tabs.get_mut(index) else { return };
        match event {
            crate::sftp::Event::FileRead { path, result } => {
                let Some(doc) = tab.docs.iter_mut().find(|d| d.remote && d.path == Path::new(&path)) else { return };
                doc.loading = false;
                match result.and_then(|(bytes, mtime)| codetext::decode(&bytes, t).map(|d| (d, mtime))) {
                    Ok(((text, crlf, bom), mtime)) => {
                        (doc.crlf, doc.bom, doc.mtime, doc.failed) = (crlf, bom, mtime, None);
                        doc.saved = text.clone();
                        doc.dirty = false;
                        doc.conflict = false;
                        doc.error = None;
                        let reveal = doc.reveal.take();
                        doc.rendered_follows(&text, cx);
                        doc.editor.update(cx, |e, cx| {
                            e.set_text(text, cx);
                            if let Some(line) = reveal {
                                e.go_to_line(line, cx);
                            }
                        });
                    }
                    // Never read: nothing to edit. A reload that failed keeps the text being edited.
                    Err(e) if doc.saved.is_empty() && !doc.dirty => doc.failed = Some(e),
                    Err(e) => doc.error = Some(e),
                }
            }
            crate::sftp::Event::FileWritten { path, result, conflict } => {
                let Some(k) = tab.docs.iter().position(|d| d.remote && d.path == Path::new(&path)) else { return };
                let doc = &mut tab.docs[k];
                let close = std::mem::take(&mut doc.close_when_saved);
                match result {
                    Ok(mtime) => {
                        doc.mtime = mtime;
                        doc.saved = doc.editor.read(cx).text().to_owned();
                        doc.dirty = false;
                        doc.conflict = false;
                        doc.error = None;
                        doc.message = Some((t.editor_saved.to_owned(), Instant::now()));
                        if close {
                            tab.docs.remove(k);
                            tab.doc = match tab.doc {
                                Some(d) if d == k => None,
                                Some(d) if d > k => Some(d - 1),
                                d => d,
                            };
                        }
                        self.fade_message(cx);
                    }
                    Err(_) if conflict => doc.conflict = true,
                    Err(e) => doc.error = Some(e),
                }
            }
            _ => return,
        }
        cx.notify();
    }

    /// The menu of the text asked something of the file shown.
    pub(super) fn doc_edit(&mut self, op: EditOp, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = self.shown_doc() {
            let editor = doc.editor.clone();
            window.focus(&editor.read(cx).focus.clone());
            editor.update(cx, |e, cx| e.edit_op(op, cx));
        }
    }

    fn doc_mut(&mut self, path: &Path) -> Option<&mut Doc> {
        self.tabs.iter_mut().flat_map(|t| t.docs.iter_mut()).find(|d| d.path == path)
    }

    /// The file shown in the tab in front, if any.
    pub(super) fn shown_doc(&self) -> Option<&Doc> {
        let tab = self.tabs.get(self.active)?;
        tab.docs.get(tab.doc?)
    }

    fn shown_doc_path(&self) -> Option<PathBuf> {
        self.shown_doc().map(|d| d.path.clone())
    }

    /// Saves the file (unless it changed elsewhere since read: then the banner asks, unless `force`).
    fn save_doc(&mut self, path: &Path, force: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let t = self.config.settings.language.strings();
        let Some(doc) = self.doc_mut(path) else { return false };
        if doc.failed.is_some() {
            return false;
        }
        let text = doc.editor.read(cx).text().to_owned();
        let data = codetext::encode(&text, doc.crlf, doc.bom);
        if doc.remote {
            // Written by the server: told when done (FileWritten).
            if doc.loading {
                return false;
            }
            let mtime = doc.mtime;
            let sent = self.tabs.iter().find(|t| t.docs.iter().any(|d| d.remote && d.path == path)).and_then(|t| t.files.as_ref()).is_some_and(|v| v.fm.write_remote(&path.display().to_string(), data, mtime, force));
            if !sent && let Some(doc) = self.doc_mut(path) {
                doc.error = Some(t.editor_disconnected.to_owned());
                doc.close_when_saved = false;
            }
            cx.notify();
            return false;
        }
        match codetext::save_local(path, &data, doc.mtime, force) {
            Ok(mtime) => {
                doc.mtime = mtime;
                doc.saved = text;
                doc.dirty = false;
                doc.conflict = false;
                doc.error = None;
                doc.message = Some((t.editor_saved.to_owned(), Instant::now()));
                // The tree shows the file as it is now.
                self.tree_changed();
                self.fade_message(cx);
                let _ = window;
                cx.notify();
                true
            }
            Err(None) => {
                doc.conflict = true;
                cx.notify();
                false
            }
            Err(Some(e)) => {
                doc.error = Some(e);
                cx.notify();
                false
            }
        }
    }

    /// The « saved » note goes after a while.
    fn fade_message(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2600)).await;
            let _ = this.update(cx, |this, cx| {
                for doc in this.tabs.iter_mut().flat_map(|t| t.docs.iter_mut()) {
                    if doc.message.as_ref().is_some_and(|(_, at)| at.elapsed() >= Duration::from_millis(2500)) {
                        doc.message = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads the file again, the edits dropped.
    fn reload_doc(&mut self, path: &Path, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        if self.doc_mut(path).is_some_and(|d| d.remote) {
            let asked = self.tabs.iter().find(|t| t.docs.iter().any(|d| d.remote && d.path == path)).and_then(|t| t.files.as_ref()).is_some_and(|v| v.fm.read_remote(&path.display().to_string()));
            if let Some(doc) = self.doc_mut(path) {
                if asked {
                    // Back on the cursor's line once read.
                    doc.reveal = Some(doc.editor.read(cx).position().0);
                    doc.loading = true;
                    doc.saved.clear();
                    doc.dirty = false;
                    doc.conflict = false;
                } else {
                    doc.error = Some(t.editor_disconnected.to_owned());
                }
            }
            cx.notify();
            return;
        }
        let read = codetext::read_local(path, t).and_then(|(bytes, mtime)| codetext::decode(&bytes, t).map(|d| (d, mtime)));
        let Some(doc) = self.doc_mut(path) else { return };
        match read {
            Ok(((text, crlf, bom), mtime)) => {
                (doc.crlf, doc.bom, doc.mtime) = (crlf, bom, mtime);
                doc.saved = text.clone();
                doc.dirty = false;
                doc.conflict = false;
                doc.error = None;
                doc.rendered_follows(&text, cx);
                doc.editor.update(cx, |e, cx| {
                    let line = e.position().0;
                    e.set_text(text, cx);
                    e.go_to_line(line, cx);
                });
            }
            // A reload that failed keeps the text being edited.
            Err(e) => doc.error = Some(e),
        }
        cx.notify();
    }

    /// Closes file `k` of the tab in front (asks first when it has unsaved changes, unless `force`).
    fn close_doc(&mut self, k: usize, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        let Some(doc) = tab.docs.get_mut(k) else { return };
        if doc.dirty && !force {
            doc.confirm_close = true;
            tab.doc = Some(k);
            tab.show_diff = false;
            cx.notify();
            return;
        }
        tab.docs.remove(k);
        tab.doc = match tab.doc {
            Some(d) if d == k => (!tab.docs.is_empty()).then(|| k.saturating_sub(1).min(tab.docs.len() - 1)),
            Some(d) if d > k => Some(d - 1),
            d => d,
        };
        match tab.doc.and_then(|d| tab.docs.get(d)) {
            Some(doc) => {
                let focus = doc.editor_focus(cx);
                window.focus(&focus);
            }
            None => self.focus_pane(window, cx),
        }
        cx.notify();
    }

    /// ⌘ W on a file: closes it (asking first if unsaved). False when no file shows.
    pub(super) fn close_shown_doc(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(k) = self.tabs.get(self.active).and_then(|t| t.doc) else { return false };
        self.close_doc(k, false, window, cx);
        true
    }

    fn doc_action(&mut self, action: DocAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        match action {
            DocAction::Terminals => {
                tab.doc = None;
                tab.show_diff = false;
                tab.show_files = false;
                self.focus_pane(window, cx);
            }
            DocAction::Files => {
                tab.doc = None;
                tab.show_diff = false;
                tab.show_files = true;
                window.focus(&self.focus);
            }
            DocAction::Show(k) => {
                tab.doc = Some(k);
                tab.show_diff = false;
                if let Some(doc) = tab.docs.get(k) {
                    let focus = doc.editor_focus(cx);
                    window.focus(&focus);
                }
            }
            DocAction::Close(k) => self.close_doc(k, false, window, cx),
        }
        cx.notify();
    }

    /// ⌘ E: from a file back to the terminals, and from the terminals to the last file shown.
    pub(super) fn toggle_docs(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(tab) = self.tabs.get_mut(self.active) else { return false };
        if tab.doc.is_some() || tab.show_diff {
            tab.doc = None;
            tab.show_diff = false;
            if tab.show_files {
                window.focus(&self.focus);
            } else {
                self.focus_pane(window, cx);
            }
            return true;
        }
        if tab.docs.is_empty() {
            return false;
        }
        let k = tab.docs.len() - 1;
        self.doc_action(DocAction::Show(k), window, cx);
        true
    }

    // The search.

    /// ⌘ F (⌘ ⌥ F with the replace field): the search bar, with the selection as the query.
    pub(super) fn open_doc_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(path) = self.shown_doc_path() else { return false };
        self.shown_doc_as_text(window, cx);
        let t = self.config.settings.language.strings();
        let selected = self.doc_mut(&path).map(|d| d.editor.read(cx).selected_text().to_owned()).filter(|s| !s.is_empty() && !s.contains('\n'));
        let has = self.doc_mut(&path).is_some_and(|d| d.find.is_some());
        if !has {
            let query = cx.new(|cx| Field::new(t.editor_find, cx));
            let with = cx.new(|cx| Field::new(t.editor_replace, cx));
            let (p1, p2) = (path.clone(), path.clone());
            let s1 = cx.subscribe_in(&query, window, move |this, _, ev: &FieldEvent, window, cx| match ev {
                FieldEvent::Changed => {
                    this.refresh_matches(&p1, cx);
                    this.jump(&p1, true, true, cx);
                }
                FieldEvent::Submit { shift, .. } => this.jump(&p1, !shift, false, cx),
                FieldEvent::Cancel => this.close_doc_find(&p1, window, cx),
                _ => {}
            });
            let s2 = cx.subscribe_in(&with, window, move |this, _, ev: &FieldEvent, window, cx| match ev {
                FieldEvent::Submit { .. } => this.replace_one(&p2, cx),
                FieldEvent::Cancel => this.close_doc_find(&p2, window, cx),
                _ => {}
            });
            if let Some(doc) = self.doc_mut(&path) {
                doc.find = Some(Find { query, replace: with, case: false, show_replace: false, matches: Vec::new(), current: None, _subs: [s1, s2] });
            }
        }
        let Some(find) = self.doc_mut(&path).and_then(|d| d.find.as_mut()) else { return true };
        find.show_replace |= replace;
        let query = find.query.clone();
        if let Some(s) = selected {
            query.update(cx, |f, cx| f.set_text(s, cx));
        }
        window.focus(&query.read(cx).focus.clone());
        self.refresh_matches(&path, cx);
        cx.notify();
        true
    }

    fn close_doc_find(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = self.doc_mut(path) {
            doc.find = None;
            let focus = doc.editor_focus(cx);
            doc.editor.update(cx, |e, cx| e.set_matches(Vec::new(), None, cx));
            window.focus(&focus);
        }
        cx.notify();
    }

    /// The matches found again (the text or the query changed).
    fn refresh_matches(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(doc) = self.doc_mut(path) else { return };
        let Some(find) = doc.find.as_mut() else { return };
        let query = find.query.read(cx).text().to_owned();
        let text = doc.editor.read(cx).text();
        find.matches = codetext::find_all(text, &query, find.case).into_iter().map(|(_, _, a, b)| a..b).collect();
        find.current = find.current.filter(|&c| c < find.matches.len());
        let (matches, current) = (find.matches.clone(), find.current);
        doc.editor.update(cx, |e, cx| e.set_matches(matches, current, cx));
    }

    /// To the next (or previous) match from the cursor; `typing`: from the selection's start, so that
    /// the match being typed stays selected.
    fn jump(&mut self, path: &Path, forward: bool, typing: bool, cx: &mut Context<Self>) {
        let Some(doc) = self.doc_mut(path) else { return };
        let Some(find) = doc.find.as_mut() else { return };
        if find.matches.is_empty() {
            find.current = None;
            doc.editor.update(cx, |e, cx| e.set_matches(Vec::new(), None, cx));
            cx.notify();
            return;
        }
        let sel = doc.editor.read(cx).selection();
        let list = &find.matches;
        let i = if typing {
            list.iter().position(|m| m.start >= sel.start).unwrap_or(0)
        } else if forward {
            list.iter().position(|m| m.start >= sel.end && *m != sel).or_else(|| list.iter().position(|m| m.start > sel.start)).unwrap_or(0)
        } else {
            list.iter().rposition(|m| m.end <= sel.start && *m != sel).unwrap_or(list.len() - 1)
        };
        find.current = Some(i);
        let (range, matches) = (list[i].clone(), list.clone());
        doc.editor.update(cx, |e, cx| {
            e.set_matches(matches, Some(i), cx);
            e.select(range, cx);
        });
        cx.notify();
    }

    fn replace_one(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(doc) = self.doc_mut(path) else { return };
        let Some(find) = doc.find.as_ref() else { return };
        let Some(range) = find.current.and_then(|i| find.matches.get(i).cloned()) else { return };
        let with = find.replace.read(cx).text().to_owned();
        doc.editor.update(cx, |e, cx| e.replace_range(range, &with, cx));
        self.refresh_matches(path, cx);
        self.jump(path, true, false, cx);
    }

    fn replace_all(&mut self, path: &Path, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(doc) = self.doc_mut(path) else { return };
        let Some(find) = doc.find.as_ref() else { return };
        let with = find.replace.read(cx).text().to_owned();
        let matches = find.matches.clone();
        let n = matches.len();
        if n == 0 {
            return;
        }
        doc.editor.update(cx, |e, cx| e.replace_all(&matches, &with, cx));
        doc.message = Some((t.editor_replaced.replace("{n}", &n.to_string()), Instant::now()));
        self.refresh_matches(path, cx);
        self.fade_message(cx);
    }

    /// ⌘ L: the go-to bar.
    pub(super) fn open_doc_goto(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(path) = self.shown_doc_path() else { return false };
        self.shown_doc_as_text(window, cx);
        let lines = self.doc_mut(&path).map_or(1, |d| d.editor.read(cx).line_count());
        let field = cx.new(|cx| Field::new(format!("1 – {lines}"), cx));
        let p = path.clone();
        let sub = cx.subscribe_in(&field, window, move |this, field, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Submit { .. } => {
                let line = field.read(cx).text().trim().parse::<usize>().ok();
                if let Some(doc) = this.doc_mut(&p) {
                    if let Some(line) = line {
                        doc.editor.update(cx, |e, cx| e.go_to_line(line, cx));
                    }
                    doc.goto = None;
                    let focus = doc.editor_focus(cx);
                    window.focus(&focus);
                }
                cx.notify();
            }
            FieldEvent::Cancel => {
                if let Some(doc) = this.doc_mut(&p) {
                    doc.goto = None;
                    let focus = doc.editor_focus(cx);
                    window.focus(&focus);
                }
                cx.notify();
            }
            _ => {}
        });
        window.focus(&field.read(cx).focus.clone());
        if let Some(doc) = self.doc_mut(&path) {
            doc.goto = Some((field, sub));
        }
        cx.notify();
        true
    }

    /// The keys of a file shown: ⌘ S, ⌘ F, ⌘ ⌥ F, ⌘ G (⇧: back), ⌘ L, Escape (closes the bars).
    /// True when one was used.
    pub(super) fn doc_key(&mut self, ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(path) = self.shown_doc_path() else { return false };
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let command = if cfg!(target_os = "macos") { m.platform } else { m.control };
        match k.key.as_str() {
            "s" if command && !m.shift => {
                self.save_doc(&path, false, window, cx);
                true
            }
            "f" if command && !m.shift => self.open_doc_find(m.alt, window, cx),
            "g" if command => {
                if self.doc_mut(&path).is_some_and(|d| d.find.is_some()) {
                    self.jump(&path, !m.shift, false, cx);
                    true
                } else {
                    false
                }
            }
            "l" if command && !m.shift => self.open_doc_goto(window, cx),
            "escape" => {
                let Some(doc) = self.doc_mut(&path) else { return false };
                if doc.confirm_close {
                    doc.confirm_close = false;
                } else if doc.goto.take().is_none() && doc.find.is_none() {
                    return false;
                } else if doc.find.is_some() && doc.goto.is_none() {
                    self.close_doc_find(&path, window, cx);
                    return true;
                }
                let focus = self.doc_mut(&path).map(|d| d.editor_focus(cx));
                if let Some(f) = focus {
                    window.focus(&f);
                }
                cx.notify();
                true
            }
            _ => false,
        }
    }

    // Drawing.

    /// The strip over the panes of a tab with files: the terminals, then each file.
    pub(super) fn docs_strip(&self, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tab = self.tabs.get(self.active)?;
        // What git compares, as a last cell.
        let diff = self.diff_label();
        // An SSH tab: its terminal, its file manager, the files opened from it.
        let files = tab.files.is_some();
        if tab.docs.is_empty() && diff.is_none() && !files {
            return None;
        }
        let t = self.config.settings.language.strings();
        let cell = |id: gpui::ElementId, glyph: &'static str, label: String, on: bool| {
            div()
                .id(id)
                .h(px(32.))
                .flex()
                .items_center()
                .gap(px(7.))
                .px(px(12.))
                .rounded(px(10.))
                .cursor_pointer()
                .text_size(px(12.5))
                .when(on, |d| d.bg(g.picked).text_color(g.text))
                .when(!on, |d| d.text_color(g.muted).hover(|s| s.bg(g.hover).text_color(g.text)))
                .child(icon(glyph, 14., if on { g.accent } else { g.muted }))
                .child(div().max_w(px(220.)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(label))
        };
        let mut strip = div().id("docs-strip").flex().items_center().gap(px(4.)).flex_none().overflow_x_scroll().child(
            cell("doc-terms".into(), "terminal", if tab.ssh.is_some() { t.files_terminal.to_owned() } else { t.ws_terminals.to_owned() }, tab.doc.is_none() && !tab.show_diff && !(files && tab.show_files))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.doc_action(DocAction::Terminals, window, cx))),
        );
        if files {
            strip = strip.child(cell("doc-files".into(), "folder", t.cat_files.to_owned(), tab.doc.is_none() && !tab.show_diff && tab.show_files).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.doc_action(DocAction::Files, window, cx))));
        }
        for (k, doc) in tab.docs.iter().enumerate() {
            let group = gpui::SharedString::from(format!("doc-{k}"));
            let close = div()
                .id(("doc-close", k))
                .size(px(18.))
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(g.hover))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.doc_action(DocAction::Close(k), window, cx);
                }))
                // Unsaved: a dot, a ✕ under the pointer.
                .child(if doc.dirty {
                    div().group_hover(group.clone(), |s| s.invisible()).size(px(7.)).rounded_full().bg(g.text).into_any_element()
                } else {
                    icon("x", 12., g.muted).into_any_element()
                })
                .when(doc.dirty, |d| d.child(div().absolute().invisible().group_hover(group.clone(), |s| s.visible()).child(icon("x", 12., g.muted))));
            strip = strip.child(
                cell(("doc", k).into(), glyph_of(&doc.name), doc.name.clone(), tab.doc == Some(k))
                    .group(group)
                    .relative()
                    .tooltip(super::tree::tooltip(doc.path.display().to_string()))
                    .on_mouse_down(MouseButton::Middle, cx.listener(move |this, _, window, cx| this.doc_action(DocAction::Close(k), window, cx)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.doc_action(DocAction::Show(k), window, cx)))
                    .child(close),
            );
        }
        if let Some(name) = diff {
            let on = tab.show_diff;
            strip = strip.child(
                cell("doc-diff".into(), "git-branch", name, on)
                    .on_mouse_down(MouseButton::Middle, cx.listener(|this, _, window, cx| this.close_diff(window, cx)))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        if let Some(tab) = this.tabs.get_mut(this.active) {
                            tab.show_diff = true;
                            tab.doc = None;
                        }
                        window.focus(&this.focus);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .id("doc-diff-close")
                            .size(px(18.))
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(g.hover))
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                this.close_diff(window, cx);
                            }))
                            .child(icon("x", 12., g.muted)),
                    ),
            );
        }
        Some(strip.into_any_element())
    }

    /// The file shown in place of the panes, if any.
    pub(super) fn doc_view(&self, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tab = self.tabs.get(self.active)?;
        let doc = tab.docs.get(tab.doc?)?;
        let t = self.config.settings.language.strings();
        let look = cx.global::<Look>().clone();
        let path = doc.path.clone();
        let mac = cfg!(target_os = "macos");
        let hint = |k: char| if mac { format!("⌘ {k}") } else { format!("Ctrl+{k}") };
        let rendered = doc.rendered.is_some();

        let button = |id: &'static str, glyph: &'static str, tip: String| {
            div()
                .id(id)
                .group(id)
                .size(px(28.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(g.hover))
                .tooltip(super::tree::tooltip(tip))
                .child(icon(glyph, 15., g.muted).group_hover(id, |s| s.text_color(g.text)))
        };
        let (p_save, p_close) = (path.clone(), path.clone());
        let save_label = format!("{}   {}", t.save, hint('S'));
        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .h(px(44.))
            .flex_none()
            .border_b_1()
            .border_color(g.edge)
            .child(icon(glyph_of(&doc.name), 16., g.accent))
            .child(div().text_size(px(14.)).font_weight(FontWeight::BOLD).child(doc.name.clone()))
            .when(doc.dirty, |d| d.child(div().size(px(7.)).rounded_full().bg(g.accent)))
            .child(div().flex_1().min_w_0().text_size(px(12.)).text_color(g.muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(doc.path.display().to_string()))
            .when(is_markdown(&doc.name), |d| {
                let p = path.clone();
                let (glyph, tip) = if rendered { ("code", t.editor_show_text) } else { ("eye", t.editor_show_rendered) };
                d.child(button("doc-rendered", glyph, tip.to_owned()).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.toggle_rendered(&p, window, cx);
                })))
            })
            .child(button("doc-find", "search", format!("{}   {}", t.editor_find, hint('F'))).on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.open_doc_find(false, window, cx);
            })))
            .child(button("doc-goto", "arrow-down", format!("{}   {}", t.editor_goto, hint('L'))).on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.open_doc_goto(window, cx);
            })))
            // Read again (a file being watched); not over unsaved changes.
            .child({
                let p = path.clone();
                let dirty = doc.dirty;
                button("doc-refresh", "refresh", if dirty { t.editor_refresh_dirty.to_owned() } else { t.editor_refresh.to_owned() })
                    .when(dirty, |d| d.opacity(0.4))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if !dirty {
                            this.reload_doc(&p, cx);
                        }
                    }))
            })
            .when(!rendered, |d| d.child({
                let editor = doc.editor.clone();
                let on = editor.read(cx).wraps();
                button("doc-wrap", "wrap", t.editor_wrap.to_owned()).when(on, |d| d.bg(g.picked)).on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    editor.update(cx, |e, cx| e.set_wrap(!on, cx));
                }))
            }))
            .child(
                div()
                    .id("doc-save")
                    .px(px(14.))
                    .py(px(6.))
                    .rounded_full()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .when(doc.dirty, |d| d.bg(g.accent).text_color(g.on_accent))
                    .when(!doc.dirty, |d| d.bg(g.hover).text_color(g.muted))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.save_doc(&p_save, false, window, cx);
                    }))
                    .child(save_label),
            )
            .child(button("doc-close", "x", format!("{}   {}", t.close, if mac { "⌘ W" } else { "Ctrl+Shift+W" })).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                if let Some(k) = this.tabs.get(this.active).and_then(|t| t.docs.iter().position(|d| d.path == p_close)) {
                    this.close_doc(k, false, window, cx);
                }
            })));

        // Banners: changed elsewhere, an error.
        let banner = |bg: gpui::Hsla| div().flex().items_center().gap(px(8.)).px(px(14.)).py(px(7.)).flex_none().bg(bg).text_size(px(12.5));
        let small = |id: &'static str, label: &'static str| div().id(id).px(px(10.)).py(px(4.)).rounded_full().bg(g.hover).cursor_pointer().hover(|s| s.bg(g.picked)).text_size(px(12.)).child(label);
        let conflict = doc.conflict.then(|| {
            let (p1, p2, p3) = (path.clone(), path.clone(), path.clone());
            banner(with_alpha_hsla(crate::ui::colors::hsla(look.theme.ansi[3]), 0.18))
                .child(div().flex_1().child(format!("⚠  {}", t.editor_conflict)))
                .child(small("doc-overwrite", t.editor_overwrite).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.save_doc(&p1, true, window, cx);
                })))
                .child(small("doc-reload", t.editor_reload).tooltip(super::tree::tooltip(t.editor_reload_hint)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.reload_doc(&p2, cx))))
                .child(small("doc-conflict-cancel", t.cancel).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(d) = this.doc_mut(&p3) {
                        d.conflict = false;
                    }
                    cx.notify();
                })))
        });
        let error = doc.error.clone().map(|e| {
            let p = path.clone();
            banner(with_alpha_hsla(crate::ui::colors::danger(), 0.15))
                .child(div().flex_1().min_w_0().text_color(crate::ui::colors::danger()).whitespace_nowrap().overflow_hidden().text_ellipsis().child(format!("⚠  {e}")))
                .child(div().id("doc-error-close").cursor_pointer().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(d) = this.doc_mut(&p) {
                        d.error = None;
                    }
                    cx.notify();
                })).child(icon("x", 12., g.muted)))
        });

        // The search bar.
        let find = doc.find.as_ref().map(|f| {
            let n = f.matches.len();
            let query_empty = f.query.read(cx).text().is_empty();
            let info = match (n, f.current) {
                (0, _) if !query_empty => t.editor_no_match.to_owned(),
                (0, _) => String::new(),
                (n, Some(c)) => format!("{} / {n}", c + 1),
                (n, None) => n.to_string(),
            };
            let field = |e: &Entity<Field>| div().w(px(280.)).px(px(10.)).py(px(5.)).rounded(px(9.)).bg(g.hover).border_1().border_color(g.edge).font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).child(e.clone());
            let (p1, p2, p3, p4, p5, p6, p7) = (path.clone(), path.clone(), path.clone(), path.clone(), path.clone(), path.clone(), path.clone());
            let show_replace = f.show_replace;
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(14.))
                .py(px(8.))
                .flex_none()
                .border_b_1()
                .border_color(g.edge)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(button("find-toggle", if show_replace { "chevron-down" } else { "chevron-right" }, t.editor_replace.to_owned()).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(f) = this.doc_mut(&p1).and_then(|d| d.find.as_mut()) {
                                f.show_replace = !f.show_replace;
                            }
                            cx.notify();
                        })))
                        .child(field(&f.query))
                        .child(div().w(px(90.)).text_size(px(12.)).text_color(if n == 0 && !query_empty { crate::ui::colors::danger() } else { g.muted }).child(info))
                        .child(button("find-prev", "arrow-up", format!("⇧ {}", hint('G'))).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.jump(&p2, false, false, cx))))
                        .child(button("find-next", "arrow-down", hint('G')).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.jump(&p3, true, false, cx))))
                        .child(
                            div()
                                .id("find-case")
                                .px(px(8.))
                                .py(px(4.))
                                .rounded(px(7.))
                                .cursor_pointer()
                                .text_size(px(12.))
                                .font_weight(FontWeight::BOLD)
                                .when(f.case, |d| d.bg(with_alpha_hsla(g.accent, 0.3)).text_color(g.text))
                                .when(!f.case, |d| d.text_color(g.muted).hover(|s| s.bg(g.hover)))
                                .tooltip(super::tree::tooltip(t.editor_case))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    if let Some(f) = this.doc_mut(&p4).and_then(|d| d.find.as_mut()) {
                                        f.case = !f.case;
                                    }
                                    this.refresh_matches(&p4, cx);
                                    cx.notify();
                                }))
                                .child("Aa"),
                        )
                        .child(div().flex_1())
                        .child(button("find-close", "x", t.close.to_owned()).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.close_doc_find(&p5, window, cx)))),
                )
                .when(show_replace, |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .pl(px(34.))
                            .child(field(&f.replace))
                            .child(small("replace-one", t.editor_replace).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.replace_one(&p6, cx))))
                            .child(small("replace-all", t.editor_replace_all).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.replace_all(&p7, cx)))),
                    )
                })
        });
        let goto = doc.goto.as_ref().map(|(f, _)| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(14.))
                .py(px(7.))
                .flex_none()
                .border_b_1()
                .border_color(g.edge)
                .text_size(px(12.5))
                .child(t.editor_goto)
                .child(div().w(px(110.)).px(px(10.)).py(px(5.)).rounded(px(9.)).bg(g.hover).border_1().border_color(g.edge).font_family(crate::ui::pane::mono_font()).child(f.clone()))
        });

        let body: AnyElement = match &doc.failed {
            Some(e) => {
                let p = path.clone();
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .child(div().text_size(px(13.5)).text_color(crate::ui::colors::danger()).child(format!("⚠  {e}")))
                    .child(small("doc-failed-close", t.close).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if let Some(k) = this.tabs.get(this.active).and_then(|t| t.docs.iter().position(|d| d.path == p)) {
                            this.close_doc(k, true, window, cx);
                        }
                    })))
                    .into_any_element()
            }
            None => match &doc.rendered {
                Some((note, _)) => div().flex_1().min_h_0().child(note.clone()).into_any_element(),
                None => div().flex_1().min_h_0().child(doc.editor.clone()).into_any_element(),
            },
        };

        // nano's shortcuts, then the status bar.
        let ctrl = |k: char| if mac { format!("⌃ {k}") } else { format!("Ctrl+{k}") };
        let alt = |k: &str| if mac { format!("⌥ {k}") } else { format!("Alt+{k}") };
        let keys = [
            (hint('S'), t.save),
            (if mac { "⌘ W".to_owned() } else { "Ctrl+Shift+W".to_owned() }, t.close),
            (hint('F'), t.editor_find),
            (if mac { "⌘ ⌥ F".to_owned() } else { "Ctrl+Alt+F".to_owned() }, t.editor_replace),
            (hint('G'), t.editor_next),
            (hint('L'), t.editor_goto),
            (ctrl('K'), t.editor_cut_line),
            (ctrl('U'), t.editor_paste_line),
            (alt(if mac { "⇧ ↓" } else { "Shift+↓" }), t.editor_duplicate_line),
            (alt("↑ ↓"), t.editor_move_line),
            (hint('/'), t.editor_comment),
            (hint('Z'), t.editor_undo),
        ];
        let hints = div().flex().flex_wrap().gap_x(px(14.)).gap_y(px(4.)).px(px(14.)).py(px(6.)).flex_none().border_t_1().border_color(g.edge).children(keys.into_iter().map(|(k, label)| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(11.5))
                .child(div().px(px(5.)).rounded(px(4.)).bg(g.hover).font_family(crate::ui::pane::mono_font()).text_size(px(11.)).text_color(g.text).child(k))
                .child(div().text_color(g.muted).child(label))
        }));
        let editor = doc.editor.read(cx);
        let (line, col) = editor.position();
        let indent = if doc.editor.read(cx).indent == "\t" { t.editor_tabs.to_owned() } else { t.editor_spaces.replace("{n}", &editor.indent.len().to_string()) };
        let status = format!(
            "{}{}    {}    {}    UTF-8{}",
            if rendered { String::new() } else { t.editor_position.replace("{l}", &line.to_string()).replace("{c}", &col.to_string()) + "    " },
            if editor.lang.name.is_empty() { t.editor_plain } else { editor.lang.name },
            indent,
            if doc.crlf { "CRLF" } else { "LF" },
            if doc.bom { " BOM" } else { "" },
        );
        let bar = div()
            .flex()
            .items_center()
            .px(px(14.))
            .h(px(26.))
            .flex_none()
            .border_t_1()
            .border_color(g.edge)
            .text_size(px(11.5))
            .text_color(g.muted)
            .children(doc.message.as_ref().map(|(m, _)| div().text_color(crate::ui::colors::success()).child(format!("✓  {m}"))))
            .child(div().flex_1())
            .child(status);

        let confirm = doc.confirm_close.then(|| self.doc_close_box(doc, g, cx));
        Some(
            div()
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .rounded(px(18.))
                .overflow_hidden()
                .bg(g.pane_focused)
                .border_1()
                .border_color(g.edge)
                .child(header)
                .children(conflict)
                .children(error)
                .children(find)
                .children(goto)
                .child(body)
                .when(doc.failed.is_none() && !rendered, |d| d.child(hints))
                .child(bar)
                .children(confirm)
                .into_any_element(),
        )
    }

    /// « Save the changes? » over the file.
    fn doc_close_box(&self, doc: &Doc, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let (p1, p2, p3) = (doc.path.clone(), doc.path.clone(), doc.path.clone());
        let b = |id: &'static str, label: &'static str, main: bool| {
            div()
                .id(id)
                .px(px(16.))
                .py(px(7.))
                .rounded_full()
                .cursor_pointer()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(13.))
                .when(main, |d| d.bg(g.accent).text_color(g.on_accent))
                .when(!main, |d| d.bg(g.hover).hover(|s| s.bg(g.picked)))
                .child(label)
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(gpui::hsla(0., 0., 0., 0.35))
            .flex()
            .items_center()
            .justify_center()
            .child(
                super::glass_panel(g)
                    .w(px(420.))
                    .p(px(20.))
                    .rounded(px(20.))
                    .bg(with_alpha_hsla(g.panel, 0.97))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().text_size(px(16.)).font_weight(FontWeight::BOLD).child(t.editor_unsaved_title.replace("{name}", &doc.name)))
                    .child(div().text_size(px(12.5)).text_color(g.muted).child(t.editor_unsaved_body))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .pt(px(8.))
                            .child(b("doc-close-cancel", t.cancel, false).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                if let Some(d) = this.doc_mut(&p1) {
                                    d.confirm_close = false;
                                    let f = d.editor_focus(cx);
                                    window.focus(&f);
                                }
                                cx.notify();
                            })))
                            .child(b("doc-close-discard", t.editor_discard, false).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                if let Some(k) = this.tabs.get(this.active).and_then(|t| t.docs.iter().position(|d| d.path == p2)) {
                                    this.close_doc(k, true, window, cx);
                                }
                            })))
                            .child(b("doc-close-save", t.save, true).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                // A file of the server: closed once written.
                                if let Some(d) = this.doc_mut(&p3).filter(|d| d.remote) {
                                    d.close_when_saved = true;
                                    d.confirm_close = false;
                                }
                                if this.save_doc(&p3, false, window, cx)
                                    && let Some(k) = this.tabs.get(this.active).and_then(|t| t.docs.iter().position(|d| d.path == p3))
                                {
                                    this.close_doc(k, true, window, cx);
                                } else if let Some(d) = this.doc_mut(&p3) {
                                    d.confirm_close = false;
                                }
                            }))),
                    ),
            )
            .into_any_element()
    }
}

/// A file's icon in the strip and the header.
fn glyph_of(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "md" | "txt" => "file-text",
        _ => "code",
    }
}
