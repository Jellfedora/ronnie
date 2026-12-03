//! The notes page, in place of the tabs (the dock's pencil, ⌘ ⇧ N): over it a bar (the folder shown,
//! a new folder and a new note, the formatting buttons, Claude's clean-up and its way back, the
//! rendering / Markdown switch, the search, closing), the folder's notes by date on the left, the
//! note on the right (see ui/noteedit.rs). The island lists the folders. The notes themselves are
//! shared by the windows (`Shared::notes`, see crate::notes).

use std::path::PathBuf;
use std::time::Duration;

use gpui::{AnyElement, ClickEvent, Context, Entity, ExternalPaths, FontWeight, MouseButton, MouseDownEvent, Pixels, Point, ScrollHandle, SharedString, Subscription, Window, div, prelude::*, px, relative};
use uuid::Uuid;

use super::panebar::{Entry as MenuEntry, Menu, PaneAction};
use super::{Glass, Shared, Shell, glass_panel, with_alpha_hsla};
use crate::i18n::Strings;
use crate::notes::{Action, Entry, Format, Note, Place, TableOp, md};
use crate::ui::code::EditOp;
use crate::ui::field::{Field, FieldEvent};
use crate::ui::icons::icon;
use crate::ui::noteedit::{NoteEditor, NoteEvent};

/// What the notes' menus and buttons ask.
#[derive(Clone)]
pub(crate) enum NotesAct {
    Do(Action),
    Format(Format),
    Table(usize, TableOp),
    FileOpen(String),
    FileSave(String),
    FileReveal(String),
    Clean,
    UndoClean,
    Rendered(bool),
    Edit(EditOp),
}

/// The page's parts in this window.
pub(super) struct NotesUi {
    editor: Entity<NoteEditor>,
    search: Entity<Field>,
    /// The folder being renamed, its field, and whether it has had the keyboard.
    rename: Option<(Uuid, Entity<Field>, bool)>,
    /// The note in the editor.
    shown: Option<Uuid>,
    /// The rendering asked last (to tell the editor).
    list_scroll: ScrollHandle,
    focus_editor: bool,
    _subs: Vec<Subscription>,
}

/// A note dragged from the list onto a folder of the island.
#[derive(Clone)]
pub(super) struct DraggedNote(pub Uuid, pub String);

impl Render for DraggedNote {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let g = cx.global::<crate::ui::Look>().glass;
        div().px(px(9.)).py(px(5.)).rounded(px(7.)).bg(g.panel).border_1().border_color(with_alpha_hsla(g.accent, 0.6)).text_size(px(13.)).text_color(g.text).child(self.1.clone())
    }
}

const TOOLBAR_H: f32 = 42.0;
const LIST_W: f32 = 300.0;
const NOTE_H: f32 = 62.0;

fn notes(cx: &gpui::App) -> &crate::notes::Notes {
    &cx.global::<Shared>().notes
}

fn notes_mut(cx: &mut gpui::App) -> &mut crate::notes::Notes {
    &mut cx.global_mut::<Shared>().notes
}

impl Shell {
    /// Shows the notes (ready to type in), or hides them.
    pub(super) fn toggle_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Some(super::Page::Notes) {
            self.close_page(window, cx);
        } else {
            self.open_notes(window, cx);
        }
    }

    pub(super) fn open_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Some(super::Page::Notes) {
            self.ensure_notes_ui(window, cx);
            if let Some(ui) = self.notes_ui.as_mut() {
                ui.focus_editor = true;
            }
        }
        self.page = Some(super::Page::Notes);
        cx.notify();
    }

    /// Back to the tabs.
    pub(super) fn close_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Some(super::Page::Notes) {
            notes_mut(cx).flush();
        }
        self.page = None;
        if let Some(p) = self.tabs.get(self.active).and_then(|t| t.panes.get(&t.focused)) {
            window.focus(&p.read(cx).focus);
        }
        cx.notify();
    }

    fn ensure_notes_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.notes_ui.is_some() {
            return;
        }
        let t = self.config.settings.language.strings();
        let editor = cx.new(|cx| {
            let mut e = NoteEditor::new(cx);
            e.image_missing = t.notes_image_missing.into();
            e
        });
        let search = cx.new(|cx| Field::new(t.notes_search, cx));
        let subs = vec![
            cx.subscribe_in(&editor, window, |this: &mut Self, editor, ev: &NoteEvent, window, cx| this.note_event(editor, ev, window, cx)),
            cx.subscribe_in(&search, window, |this: &mut Self, field, ev: &FieldEvent, window, cx| match ev {
                FieldEvent::Changed => {
                    let query = field.read(cx).text().to_owned();
                    let n = notes_mut(cx);
                    n.search = query;
                    if n.selected.is_none_or(|s| !n.listed().iter().any(|note| note.id == s)) {
                        let first = n.listed().first().map(|note| note.id);
                        n.select(first);
                    }
                    cx.refresh_windows();
                }
                FieldEvent::Cancel => {
                    field.update(cx, |f, cx| f.set_text("", cx));
                    notes_mut(cx).search.clear();
                    if let Some(ui) = this.notes_ui.as_ref() {
                        let focus = ui.editor.read(cx).focus.clone();
                        window.focus(&focus);
                    }
                    cx.refresh_windows();
                }
                _ => {}
            }),
        ];
        self.notes_ui = Some(NotesUi { editor, search, rename: None, shown: None, list_scroll: ScrollHandle::new(), focus_editor: false, _subs: subs });
    }

    fn note_event(&mut self, editor: &Entity<NoteEditor>, ev: &NoteEvent, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        match ev {
            NoteEvent::Changed => {
                let Some(id) = self.notes_ui.as_ref().and_then(|u| u.shown) else { return };
                let text = editor.read(cx).text().to_owned();
                notes_mut(cx).set_note_text(id, &text);
                cx.global::<Shared>().waker.request_repaint_after(Duration::from_millis(1100));
                cx.refresh_windows();
            }
            NoteEvent::Open(target) => self.open_note_target(target, window, cx),
            NoteEvent::FileMenu(url, at) => {
                let entries = vec![
                    MenuEntry::item_owned(t.notes_file_open.to_owned(), PaneAction::Notes(NotesAct::FileOpen(url.clone()))),
                    MenuEntry::item_owned(t.notes_file_save.to_owned(), PaneAction::Notes(NotesAct::FileSave(url.clone()))),
                    MenuEntry::item_owned(t.reveal_file.to_owned(), PaneAction::Notes(NotesAct::FileReveal(url.clone()))),
                ];
                self.menu = Some(Menu::new(*at, entries));
                cx.notify();
            }
            NoteEvent::CellMenu(table, row, col, cols, at) => {
                let (table, row, col, cols) = (*table, *row, *col, *cols);
                let item = |label: &str, enabled: bool, op: TableOp| MenuEntry::Item { label: label.to_owned(), hint: String::new(), enabled, action: PaneAction::Notes(NotesAct::Table(table, op)), checked: None, mono: false };
                let entries = vec![
                    item(t.notes_row_below, true, TableOp::RowBelow(row)),
                    item(t.notes_col_right, true, TableOp::ColRight(col)),
                    MenuEntry::Separator,
                    item(t.notes_delete_row, row > 0, TableOp::DeleteRow(row)),
                    item(t.notes_delete_col, cols > 1, TableOp::DeleteCol(col)),
                ];
                self.menu = Some(Menu::new(*at, entries));
                cx.notify();
            }
            NoteEvent::TextMenu(at) => {
                let (selected, writable) = {
                    let e = editor.read(cx);
                    (e.has_selection(), !e.read_only)
                };
                let key = |k: char| if cfg!(target_os = "macos") { format!("⌘{k}") } else { format!("Ctrl+{k}") };
                let item = |label: &str, k: char, enabled: bool, op: EditOp| MenuEntry::Item { label: label.to_owned(), hint: key(k), enabled, action: PaneAction::Notes(NotesAct::Edit(op)), checked: None, mono: false };
                let entries = vec![item(t.cut, 'X', selected && writable, EditOp::Cut), item(t.copy, 'C', selected, EditOp::Copy), item(t.paste, 'V', writable, EditOp::Paste), MenuEntry::Separator, item(t.select_all, 'A', true, EditOp::SelectAll)];
                self.menu = Some(Menu::new(*at, entries));
                cx.notify();
            }
            NoteEvent::Pasted(..) => {}
        }
    }

    /// A link of a note opened: a web address, or a document kept with the notes (other files, such as
    /// archives or programs, are saved where the user picks rather than opened).
    fn open_note_target(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        if md::is_file(target) && !md::resolve(target).is_some_and(|p| md::is_document(&p)) {
            self.save_note_file(target, window, cx);
        } else {
            md::open_target(target);
        }
    }

    /// A file of a note copied where the user picks, under its name.
    fn save_note_file(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = md::resolve(target) else { return };
        let stored = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Its name without what made it unique.
        let name = stored.split_once('-').map_or(stored.as_str(), |(_, n)| n).to_owned();
        let dir = directories::UserDirs::new().and_then(|d| d.download_dir().map(|p| p.to_path_buf())).or_else(|| directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf())).unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        let t = self.config.settings.language.strings();
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(out))) = rx.await else { return };
            if let Err(e) = std::fs::copy(&path, &out) {
                let message = t.notes_save_file_error.replace("{file}", &out.display().to_string()).replace("{e}", &e.to_string());
                let _ = cx.update(|_, cx| {
                    notes_mut(cx).notify(message);
                    cx.refresh_windows();
                });
            }
        })
        .detach();
    }

    /// What the notes' menus and buttons asked.
    pub(super) fn notes_action(&mut self, act: NotesAct, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        self.ensure_notes_ui(window, cx);
        let Some(editor) = self.notes_ui.as_ref().map(|u| u.editor.clone()) else { return };
        match act {
            NotesAct::Do(action) => {
                if action.shows() && self.page != Some(super::Page::Notes) {
                    self.page = Some(super::Page::Notes);
                }
                let close = action == Action::Close;
                let focus = matches!(action, Action::NewNote | Action::NewNoteIn(_));
                notes_mut(cx).apply(action, t);
                if close {
                    return self.close_page(window, cx);
                }
                if focus && let Some(ui) = self.notes_ui.as_mut() {
                    ui.focus_editor = true;
                }
            }
            NotesAct::Format(Format::Image | Format::Attach) => {
                let rx = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
                let images_only = matches!(act, NotesAct::Format(Format::Image));
                cx.spawn_in(window, async move |this, cx| {
                    let Ok(Ok(Some(paths))) = rx.await else { return };
                    let paths: Vec<PathBuf> = if images_only { paths.into_iter().filter(|p| md::is_image(&p.to_string_lossy())).collect() } else { paths };
                    let _ = this.update_in(cx, |this, window, cx| this.attach_to_note(paths, window, cx));
                })
                .detach();
            }
            NotesAct::Format(f) => editor.update(cx, |e, cx| e.format(f, t.notes_link_text, t.notes_column, window, cx)),
            NotesAct::Table(table, op) => editor.update(cx, |e, cx| e.table_op(table, op, window, cx)),
            NotesAct::Edit(op) => editor.update(cx, |e, cx| e.edit_op(op, window, cx)),
            NotesAct::FileOpen(url) => self.open_note_target(&url, window, cx),
            NotesAct::FileSave(url) => self.save_note_file(&url, window, cx),
            NotesAct::FileReveal(url) => {
                if let Some(path) = md::resolve(&url) {
                    crate::config::reveal(&path);
                }
            }
            NotesAct::Clean => {
                let Some(id) = notes(cx).selected else { return };
                let waker = cx.global::<Shared>().waker.clone();
                notes_mut(cx).clean(id, t.notes_clean_prompt, waker);
            }
            NotesAct::UndoClean => {
                if let Some(id) = notes(cx).selected {
                    notes_mut(cx).undo_clean(id);
                }
            }
            NotesAct::Rendered(on) => {
                notes_mut(cx).rendered = on;
                if let Some(ui) = self.notes_ui.as_mut() {
                    ui.focus_editor = true;
                }
            }
        }
        cx.refresh_windows();
    }

    /// Files (dropped, or picked) kept with the notes and put in the note at the cursor.
    fn attach_to_note(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(editor) = self.notes_ui.as_ref().map(|u| u.editor.clone()) else { return };
        if notes(cx).selected.is_none_or(|id| notes(cx).note(id).is_some_and(|n| n.trashed.is_some())) {
            return;
        }
        let mut items = Vec::new();
        for path in paths {
            match md::attach(&path) {
                Ok(md) => items.push(md),
                Err(e) => notes_mut(cx).notify(t.notes_attach_error.replace("{file}", &path.display().to_string()).replace("{e}", &e)),
            }
        }
        editor.update(cx, |e, cx| e.insert_files(items, window, cx));
    }

    /// ⌘ B, ⌘ I in the note, ⌘ F, ⌘ W and ⌘ E on the notes page. Whether the key was for them.
    pub(super) fn notes_key(&mut self, ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.page != Some(super::Page::Notes) {
            return false;
        }
        let k = &ev.keystroke;
        let s = self.config.settings.shortcuts.clone();
        let hit = |sc: &crate::config::Shortcut| crate::ui::keys::matches(sc, k);
        let command = if cfg!(target_os = "macos") { k.modifiers.platform } else { k.modifiers.control };
        let editing = self.notes_ui.as_ref().is_some_and(|u| u.editor.read(cx).editing(window, cx));
        if editing && command && !k.modifiers.shift && !k.modifiers.alt && matches!(k.key.as_str(), "b" | "i") {
            let f = if k.key == "b" { Format::Bold } else { Format::Italic };
            self.notes_action(NotesAct::Format(f), window, cx);
            return true;
        }
        if hit(&s.find_text) {
            if let Some(ui) = self.notes_ui.as_ref() {
                let focus = ui.search.read(cx).focus.clone();
                window.focus(&focus);
            }
            return true;
        }
        if hit(&s.close_pane) || hit(&s.toggle_notes) {
            self.close_page(window, cx);
            return true;
        }
        if hit(&s.toggle_files) {
            let on = !notes(cx).rendered;
            self.notes_action(NotesAct::Rendered(on), window, cx);
            return true;
        }
        // The panes' shortcuts have nothing to act on here.
        hit(&s.split_right) || hit(&s.split_down) || hit(&s.find_commands) || hit(&s.clear_pane) || hit(&s.zoom_pane)
    }

    /// The editor and the fields kept in step with the notes (another window, Claude, a click).
    fn sync_notes_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        if notes_mut(cx).poll_clean() {
            cx.refresh_windows();
        }
        if notes_mut(cx).tick() {
            cx.global::<Shared>().waker.request_repaint_after(Duration::from_millis(1100));
        }
        let Some(ui) = self.notes_ui.as_mut() else { return };
        let n = &cx.global::<Shared>().notes;
        let selected = n.selected.filter(|id| n.note(*id).is_some());
        let note = selected.and_then(|id| n.note(id)).cloned();
        let rendered = n.rendered;
        let rename = n.rename.clone();
        let search = n.search.clone();
        if ui.search.read(cx).text() != search {
            ui.search.update(cx, |f, cx| {
                f.set_text(search.clone(), cx);
                f.select_range(search.len()..search.len());
            });
        }
        let editor = ui.editor.clone();
        let focus_editor = std::mem::take(&mut ui.focus_editor);
        if ui.shown != selected {
            ui.shown = selected;
            let text = note.as_ref().map(|n| n.text.clone()).unwrap_or_default();
            let empty = text.trim().is_empty();
            editor.update(cx, |e, cx| e.set_text(text, empty, cx));
        } else if let Some(note) = &note
            && !editor.read(cx).editing(window, cx)
        {
            let text = note.text.clone();
            editor.update(cx, |e, cx| e.sync_text(&text, cx));
        }
        let trashed = note.as_ref().is_some_and(|n| n.trashed.is_some());
        let header: Option<SharedString> = note.as_ref().map(|n| md::long_date(n.updated, t).into());
        editor.update(cx, |e, _| {
            e.raw = !rendered && !trashed;
            e.read_only = trashed;
            e.header = header;
            e.placeholder = SharedString::default();
        });
        if focus_editor && note.is_some() && !trashed {
            editor.update(cx, |e, cx| e.focus_text(window, cx));
        }
        // A folder being named: its field, its text selected, the keyboard in it.
        match (&rename, &mut ui.rename) {
            (Some((id, name)), Some((rid, field, had))) if id == rid => {
                let focused = field.read(cx).focus.is_focused(window);
                if focused {
                    *had = true;
                } else if *had {
                    // Left: the name kept.
                    let typed = field.read(cx).text().to_owned();
                    let _ = name;
                    let n = notes_mut(cx);
                    if let Some(r) = n.rename.as_mut() {
                        r.1 = typed;
                    }
                    n.finish_rename(true);
                    if let Some(ui) = self.notes_ui.as_mut() {
                        ui.rename = None;
                    }
                    cx.refresh_windows();
                }
            }
            (Some((id, name)), _) => {
                let (id, name) = (*id, name.clone());
                let field = cx.new(|cx| {
                    let mut f = Field::new("", cx);
                    f.set_text(name, cx);
                    f
                });
                let sub = cx.subscribe_in(&field, window, |this: &mut Self, field, ev: &FieldEvent, _, cx| match ev {
                    FieldEvent::Submit { .. } | FieldEvent::Cancel => {
                        let keep = matches!(ev, FieldEvent::Submit { .. });
                        let typed = field.read(cx).text().to_owned();
                        let n = notes_mut(cx);
                        if let Some(r) = n.rename.as_mut() {
                            r.1 = typed;
                        }
                        n.finish_rename(keep);
                        if let Some(ui) = this.notes_ui.as_mut() {
                            ui.rename = None;
                        }
                        cx.refresh_windows();
                    }
                    _ => {}
                });
                window.focus(&field.read(cx).focus);
                if let Some(ui) = self.notes_ui.as_mut() {
                    ui._subs.push(sub);
                    ui.rename = Some((id, field, false));
                }
            }
            (None, Some(_)) => ui.rename = None,
            (None, None) => {}
        }
    }

    /// The page: its bar, the notes of the folder, the note.
    pub(super) fn notes_view(&mut self, g: &Glass, page_w: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_notes_ui(window, cx);
        self.sync_notes_ui(window, cx);
        let t = self.config.settings.language.strings();
        let list_w = LIST_W.min(page_w * 0.4);
        let bar = self.notes_toolbar(g, t, page_w, list_w, cx);
        let list = self.notes_list(g, t, list_w, cx);
        let note = self.notes_note(g, t, cx);
        glass_panel(g)
            .id("notes")
            .size_full()
            .rounded(px(20.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(bar)
            .child(div().flex_1().min_h_0().flex().child(list).child(note))
            .into_any_element()
    }

    fn notes_toolbar(&mut self, g: &Glass, t: &'static Strings, page_w: f32, list_w: f32, cx: &mut Context<Self>) -> AnyElement {
        let n = notes(cx);
        let searching = !n.search.trim().is_empty();
        let title = if searching { t.notes_search.to_owned() } else { n.place_name(n.place, t) };
        let parent = match n.place {
            Place::Folder(Some(id)) if !searching => n.parent_of(id),
            _ => None,
        };
        let back = matches!(n.place, Place::Folder(Some(id)) if !searching && n.parent_of(id).is_some());
        let folder = if let Place::Folder(f) = n.place { Some(f) } else { None };
        let note = n.selected.and_then(|id| n.note(id));
        let trashed = note.map(|n| n.trashed.is_some());
        let rendered = n.rendered;
        let selected = n.selected;
        let cleaning = n.cleaning.as_ref().is_some_and(|(id, ..)| Some(*id) == selected);
        let failed = n.clean_failed.is_some_and(|at| at.elapsed() < Duration::from_secs(8));
        let can_undo = selected.is_some_and(|id| n.can_undo_clean(id));
        let has_text = note.is_some_and(|n| !n.text.trim().is_empty());
        let installed = self.claude_installed;
        let mode_key = self.config.settings.shortcuts.toggle_files.label();
        let tool = |id: SharedString, glyph: &'static str, tip: String| {
            div()
                .id(id)
                .size(px(28.))
                .flex_none()
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(g.hover))
                .tooltip(super::tree::tooltip(tip.clone()))
                .child(icon(glyph, 16., g.text))
        };
        // Over the list: back, the folder, a new folder, a new note.
        let left = div()
            .w(px(list_w))
            .flex_none()
            .h_full()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(10.))
            .border_r_1()
            .border_color(g.edge)
            .when(back, |d| {
                d.child(tool("notes-up".into(), "chevron-left", t.notes_up.to_owned()).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.notes_action(NotesAct::Do(Action::Place(Place::Folder(parent))), window, cx))))
            })
            .child(div().flex_1().min_w_0().pl(px(4.)).text_size(px(14.)).font_weight(FontWeight::BOLD).whitespace_nowrap().overflow_hidden().text_ellipsis().child(title))
            .when_some(folder, |d, f| {
                let tip = if f.is_some() { t.notes_new_subfolder } else { t.notes_new_folder };
                d.child(tool("notes-new-folder".into(), "folder-plus", tip.to_owned()).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.notes_action(NotesAct::Do(Action::NewSubfolder(f)), window, cx))))
            })
            .child(tool("notes-new".into(), "compose", t.notes_new.to_owned()).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.notes_action(NotesAct::Do(Action::NewNote), window, cx))));
        // Right: the formatting buttons (those without room in a menu), Claude, the switch, the search, closing.
        let right_w = page_w - list_w;
        let search_w = ((right_w - 28.0) * 0.35).clamp(90.0, 220.0);
        let mut used = 28.0 + 8.0 + search_w + 12.0;
        let editable = trashed == Some(false);
        let switch = editable.then(|| {
            used += 150.0;
            let seg = |id: &'static str, label: &'static str, on: bool, value: bool| {
                let tip = t.notes_mode_tip.replace("{key}", &mode_key);
                div()
                    .id(id)
                    .px(px(10.))
                    .h(px(22.))
                    .rounded(px(5.))
                    .flex()
                    .items_center()
                    .text_size(px(12.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(g.picked).border_1().border_color(with_alpha_hsla(g.accent, 0.45)).text_color(g.text))
                    .when(!on, |d| d.text_color(g.muted).hover(|s| s.bg(g.hover)))
                    .tooltip(super::tree::tooltip(tip.clone()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.notes_action(NotesAct::Rendered(value), window, cx)))
                    .child(label)
            };
            div().flex().flex_none().p(px(2.)).gap(px(2.)).rounded(px(7.)).bg(g.hover).child(seg("notes-rendered", t.notes_rendered, rendered, true)).child(seg("notes-markdown", t.notes_markdown, !rendered, false))
        });
        let clean = editable.then(|| {
            used += 34.0;
            let tip = if !installed { t.notes_clean_missing } else if cleaning { t.notes_cleaning } else if failed { t.notes_clean_failed } else { t.notes_clean };
            let usable = installed && has_text && !cleaning;
            div()
                .id("notes-clean")
                .size(px(28.))
                .flex_none()
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .when(usable, |d| d.cursor_pointer().hover(|s| s.bg(g.hover)))
                .tooltip(super::tree::tooltip(tip.to_owned()))
                .when(usable, |d| d.on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.notes_action(NotesAct::Clean, window, cx))))
                .child(if cleaning { icon("refresh", 15., g.muted).into_any_element() } else { div().opacity(if installed { 1.0 } else { 0.3 }).when(failed, |d| d.rounded_full().border_1().border_color(crate::ui::colors::danger())).child(super::claudelist::claude_mark(16.)).into_any_element() })
        });
        let undo = (editable && can_undo).then(|| {
            used += 34.0;
            tool("notes-clean-back".into(), "undo", t.notes_clean_back.to_owned()).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.notes_action(NotesAct::UndoClean, window, cx)))
        });
        let mut formats = Vec::new();
        let mut overflow: Vec<(Format, String)> = Vec::new();
        if editable {
            let room = right_w - used - 14.0;
            let buttons = Format::buttons(t);
            let mut x = 0.0;
            for (k, b) in buttons.iter().enumerate() {
                match b {
                    None if overflow.is_empty() => {
                        formats.push(div().w(px(1.)).h(px(18.)).mx(px(4.)).bg(g.edge).into_any_element());
                        x += 10.0;
                    }
                    None => {}
                    Some((f, glyph, tip)) => {
                        let last = buttons[k + 1..].iter().all(Option::is_none);
                        let needed = if last { 28.0 } else { 60.0 };
                        if !overflow.is_empty() || x + needed > room {
                            overflow.push((*f, tip.clone()));
                            continue;
                        }
                        let f = *f;
                        formats.push(
                            tool(format!("notes-format-{f:?}").into(), glyph, tip.clone())
                                // Not taking the keyboard from the note.
                                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.notes_action(NotesAct::Format(f), window, cx)))
                                .into_any_element(),
                        );
                        x += 30.0;
                    }
                }
            }
            if !overflow.is_empty() {
                let entries: Vec<MenuEntry> = overflow.iter().map(|(f, tip)| MenuEntry::item_owned(tip.clone(), PaneAction::Notes(NotesAct::Format(*f)))).collect();
                let entries = std::rc::Rc::new(std::cell::RefCell::new(Some(entries)));
                formats.push(
                    tool("notes-format-more".into(), "more", t.notes_more.to_owned())
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                window.prevent_default();
                                let overflow = overflow.clone();
                                let _ = &entries;
                                let entries: Vec<MenuEntry> = overflow.iter().map(|(f, tip)| MenuEntry::item_owned(tip.clone(), PaneAction::Notes(NotesAct::Format(*f)))).collect();
                                this.menu = Some(Menu::new(ev.position, entries));
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                );
            }
        }
        let search = self.notes_ui.as_ref().map(|u| u.search.clone());
        let right = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(10.))
            .children(formats)
            .child(div().flex_1())
            .children(undo)
            .children(clean)
            .children(switch.map(|s| div().ml(px(6.)).child(s)))
            .child(div().ml(px(8.)).w(px(search_w)).h(px(26.)).flex_none().px(px(9.)).rounded(px(7.)).bg(g.hover).flex().items_center().gap(px(6.)).text_size(px(12.5)).child(icon("search", 12., g.muted)).children(search))
            .child(tool("notes-close".into(), "x", t.notes_close.to_owned()).ml(px(6.)).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.notes_action(NotesAct::Do(Action::Close), window, cx))));
        div().h(px(TOOLBAR_H)).flex_none().flex().border_b_1().border_color(g.edge).child(left).child(right).into_any_element()
    }

    fn notes_list(&mut self, g: &Glass, t: &'static Strings, list_w: f32, cx: &mut Context<Self>) -> AnyElement {
        let n = notes(cx);
        let now = chrono::Local::now();
        let searching = !n.search.trim().is_empty();
        let show_folder = searching || n.place == Place::Trash;
        let listed: Vec<Note> = n.listed().into_iter().cloned().collect();
        let folders = n.folder_paths();
        let subfolders: Vec<(Uuid, String, usize)> = match n.place {
            Place::Folder(Some(id)) if !searching => n.children(Some(id)).iter().map(|f| (f.id, f.name.clone(), n.count_in(f.id))).collect(),
            _ => Vec::new(),
        };
        let place = n.place;
        let selected = n.selected;
        let error = n.error.clone();
        let folder_name = |id: Option<Uuid>| id.and_then(|id| folders.iter().find(|(f, _)| *f == id)).map_or(t.notes_default.to_owned(), |(_, name)| name.clone());
        let renaming = self.notes_ui.as_ref().and_then(|u| u.rename.as_ref().map(|(id, f, _)| (*id, f.clone())));
        let mut rows: Vec<AnyElement> = Vec::new();
        if listed.is_empty() && subfolders.is_empty() {
            rows.push(div().pt(px(48.)).w_full().flex().justify_center().text_size(px(13.)).text_color(g.muted).child(if searching { t.notes_no_result } else { t.notes_empty }).into_any_element());
        }
        if !subfolders.is_empty() {
            rows.push(div().h(px(8.)).into_any_element());
        }
        for (id, name, count) in subfolders {
            let accent = g.accent;
            let field = renaming.as_ref().filter(|(r, _)| *r == id).map(|(_, f)| f.clone());
            rows.push(
                div()
                    .id(SharedString::from(format!("notes-sub-{id}")))
                    .h(px(36.))
                    .flex_none()
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .cursor_pointer()
                    .hover(|s| s.bg(g.hover))
                    .drag_over::<DraggedNote>(move |s, _, _, _| s.border_1().border_color(accent).bg(with_alpha_hsla(accent, 0.12)))
                    .on_drop(cx.listener(move |this, d: &DraggedNote, window, cx| this.notes_action(NotesAct::Do(Action::Move(d.0, Some(id))), window, cx)))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        let action = if ev.click_count() >= 2 { Action::RenameFolder(id) } else { Action::Place(Place::Folder(Some(id))) };
                        this.notes_action(NotesAct::Do(action), window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            this.notes_place_menu(Place::Folder(Some(id)), ev.position, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(icon("folder", 15., g.accent))
                    .child(match field {
                        Some(f) => div().flex_1().px(px(6.)).py(px(2.)).rounded(px(5.)).bg(g.hover).border_1().border_color(g.accent).text_size(px(13.)).child(f).into_any_element(),
                        None => div().flex_1().min_w_0().text_size(px(13.5)).font_weight(FontWeight::BOLD).whitespace_nowrap().overflow_hidden().text_ellipsis().child(name).into_any_element(),
                    })
                    .when(count > 0, |d| d.child(div().text_size(px(12.)).text_color(g.muted).child(count.to_string())))
                    .into_any_element(),
            );
        }
        let mut section: Option<String> = None;
        for note in &listed {
            let here = if note.pinned && place != Place::Trash { t.notes_pinned.to_owned() } else { md::date_section(note.updated, now, t) };
            if section.as_ref() != Some(&here) {
                rows.push(div().pt(px(if section.is_some() { 14. } else { 10. })).h(px(if section.is_some() { 36. } else { 32. })).flex_none().px(px(10.)).flex().items_end().text_size(px(12.5)).font_weight(FontWeight::BOLD).text_color(g.muted).child(here.clone()).into_any_element());
                section = Some(here);
            }
            let id = note.id;
            let picked = selected == Some(id);
            let title = md::title_of(&note.text).unwrap_or(t.notes_new).to_owned();
            let date = md::short_date(note.updated, now, t);
            let preview = md::preview_of(&note.text).unwrap_or_else(|| t.notes_no_text.to_owned());
            let in_trash = note.trashed.is_some();
            let pinned = note.pinned;
            let folder = note.folder;
            let row = div()
                .id(SharedString::from(format!("note-{id}")))
                .h(px(NOTE_H))
                .flex_none()
                .rounded(px(8.))
                .px(px(11.))
                .py(px(9.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .cursor_pointer()
                .when(picked, |d| d.bg(with_alpha_hsla(g.accent, 0.25)))
                .when(!picked, |d| d.hover(|s| s.bg(g.hover)))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.notes_action(NotesAct::Do(Action::Select(id)), window, cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        this.notes_note_menu(id, in_trash, pinned, folder, ev.position, cx);
                        cx.stop_propagation();
                    }),
                )
                .when(!in_trash, |d| d.on_drag(DraggedNote(id, title.clone()), |d, _, _, cx| cx.new(|_| d.clone())))
                .child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).whitespace_nowrap().overflow_hidden().text_ellipsis().child(title))
                .child(div().flex().gap(px(8.)).text_size(px(12.)).whitespace_nowrap().overflow_hidden().child(div().flex_none().child(date)).child(div().min_w_0().text_color(g.muted).overflow_hidden().text_ellipsis().child(preview)))
                .when(show_folder, |d| d.child(div().flex().items_center().gap(px(4.)).text_size(px(11.)).text_color(g.muted).child(icon("folder", 11., g.muted)).child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(folder_name(folder)))));
            rows.push(row.into_any_element());
            if !show_folder && !picked {
                rows.push(div().mx(px(11.)).h(px(1.)).flex_none().bg(g.edge).into_any_element());
            }
        }
        let scroll = self.notes_ui.as_ref().map(|u| u.list_scroll.clone()).unwrap_or_default();
        div()
            .w(px(list_w))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(g.edge)
            .child(div().id("notes-list").flex_1().min_h_0().overflow_y_scroll().track_scroll(&scroll).px(px(8.)).pb(px(12.)).flex().flex_col().children(rows))
            .when_some(error, |d, e| d.child(div().px(px(10.)).py(px(6.)).text_size(px(11.)).text_color(crate::ui::colors::danger()).child(t.notes_save_error.replace("{e}", &e))))
            .into_any_element()
    }

    fn notes_note(&mut self, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> AnyElement {
        let n = notes(cx);
        let Some(note) = n.selected.and_then(|id| n.note(id)) else {
            return div().flex_1().h_full().flex().items_center().justify_center().text_size(px(14.)).text_color(g.muted).child(t.notes_none).into_any_element();
        };
        let trashed = note.trashed.is_some();
        let notice = n.notice.as_ref().filter(|(_, at)| at.elapsed() < Duration::from_secs(8)).map(|(m, _)| m.clone());
        if notice.is_some() {
            cx.global::<Shared>().waker.request_repaint_after(Duration::from_secs(1));
        }
        let editor = self.notes_ui.as_ref().map(|u| u.editor.clone());
        let accent = g.accent;
        let drop_text = t.notes_drop;
        div()
            .id("notes-note")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .relative()
            .when_some(notice, |d, m| d.child(div().px(px(28.)).pt(px(10.)).text_size(px(12.)).text_color(crate::ui::colors::danger()).child(m)))
            .when(trashed, |d| d.child(div().mx(px(28.)).mt(px(10.)).h(px(30.)).rounded(px(7.)).bg(g.hover).flex().items_center().justify_center().text_size(px(12.)).text_color(g.muted).child(t.notes_in_trash)))
            .child(div().flex_1().min_h_0().children(editor))
            .when(!trashed, |d| {
                d.drag_over::<ExternalPaths>(move |s, _, _, _| s.border_2().border_color(with_alpha_hsla(accent, 0.8)).bg(with_alpha_hsla(accent, 0.06)).rounded(px(12.)))
                    .on_drop(cx.listener(|this, p: &ExternalPaths, window, cx| this.attach_to_note(p.paths().to_vec(), window, cx)))
                    .child(div().absolute().bottom(px(16.)).left_0().right_0().flex().justify_center().text_size(px(12.)).text_color(with_alpha_hsla(accent, 0.0)).child(drop_text))
            })
            .into_any_element()
    }

    /// Right-click menu of a note of the list.
    fn notes_note_menu(&mut self, id: Uuid, trashed: bool, pinned: bool, folder: Option<Uuid>, at: Point<Pixels>, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let act = |a: Action| PaneAction::Notes(NotesAct::Do(a));
        let entries = if trashed {
            vec![MenuEntry::item_owned(t.notes_restore.to_owned(), act(Action::Restore(id))), MenuEntry::item_owned(t.notes_delete_forever.to_owned(), act(Action::Purge(id)))]
        } else {
            let folders = notes(cx).folder_paths();
            let moves: Vec<MenuEntry> = std::iter::once((None, t.notes_default.to_owned()))
                .chain(folders.into_iter().map(|(f, name)| (Some(f), name)))
                .map(|(f, name)| MenuEntry::Item { label: name, hint: String::new(), enabled: f != folder, action: act(Action::Move(id, f)), checked: None, mono: false })
                .collect();
            vec![
                MenuEntry::item_owned(if pinned { t.notes_unpin } else { t.notes_pin }.to_owned(), act(Action::Pin(id, !pinned))),
                MenuEntry::item_owned(t.duplicate.to_owned(), act(Action::Duplicate(id))),
                MenuEntry::Sub { label: t.notes_move_to.to_owned(), entries: moves },
                MenuEntry::Separator,
                MenuEntry::item_owned(t.notes_delete.to_owned(), act(Action::Trash(id))),
            ]
        };
        self.menu = Some(Menu::new(at, entries));
        cx.notify();
    }

    /// Right-click menu of a folder of notes (or of their bin).
    fn notes_place_menu(&mut self, place: Place, at: Point<Pixels>, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let act = |a: Action| PaneAction::Notes(NotesAct::Do(a));
        let entries = match place {
            Place::Trash => vec![MenuEntry::item_owned(t.notes_empty_trash.to_owned(), act(Action::EmptyTrash))],
            Place::Folder(folder) => {
                let mut e = vec![MenuEntry::item_owned(t.notes_new.to_owned(), act(Action::NewNoteIn(folder)))];
                if let Some(id) = folder {
                    e.push(MenuEntry::item_owned(t.notes_new_subfolder.to_owned(), act(Action::NewSubfolder(Some(id)))));
                    e.push(MenuEntry::item_owned(t.notes_rename.to_owned(), act(Action::RenameFolder(id))));
                    e.push(MenuEntry::Separator);
                    e.push(MenuEntry::item_owned(t.notes_delete_folder.to_owned(), act(Action::DeleteFolder(id))));
                }
                e
            }
        };
        self.menu = Some(Menu::new(at, entries));
        cx.notify();
    }

    /// Steps for trying the page (debug hook RONNIE_GPUI_NOTES, split on ';'): `raw`, `trash`,
    /// `select:N` (the N-th note listed), `cursor:N` (the note's byte N, the text focused), `cell:T,R,C`.
    pub(super) fn notes_steps(&mut self, steps: &str, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        for step in steps.split(';').map(str::trim) {
            let (what, arg) = step.split_once(':').unwrap_or((step, ""));
            match what {
                "raw" => notes_mut(cx).rendered = false,
                "trash" => notes_mut(cx).apply(Action::Place(Place::Trash), t),
                "select" => {
                    let id = notes(cx).listed().get(arg.parse::<usize>().unwrap_or(0)).map(|n| n.id);
                    if let Some(id) = id {
                        notes_mut(cx).select(Some(id));
                    }
                }
                "cursor" => {
                    self.sync_notes_ui(window, cx);
                    if let Some(e) = self.notes_ui.as_ref().map(|u| u.editor.clone()) {
                        let at = arg.parse().unwrap_or(0);
                        e.update(cx, |e, cx| e.debug_cursor(at, window, cx));
                    }
                }
                "type" | "key" => {
                    if let Some(e) = self.notes_ui.as_ref().map(|u| u.editor.clone()) {
                        let arg = arg.to_owned();
                        e.update(cx, |e, cx| if what == "type" { e.debug_type(&arg, window, cx) } else { e.debug_key(&arg, window, cx) });
                    }
                }
                "cell" => {
                    self.sync_notes_ui(window, cx);
                    let v: Vec<usize> = arg.split(',').filter_map(|x| x.parse().ok()).collect();
                    if let (Some(e), [t, r, c]) = (self.notes_ui.as_ref().map(|u| u.editor.clone()), v.as_slice()) {
                        e.update(cx, |e, cx| e.debug_cell(*t, *r, *c, window, cx));
                    }
                }
                _ => {}
            }
        }
    }

    /// The notes Claude left: added (or changed), each told in a notice that leads to it.
    pub(super) fn take_claude_notes(&mut self, cx: &mut Context<Self>) {
        let queue = cx.global::<Shared>().claude_notes.clone();
        let left: Vec<crate::claude::NewNote> = std::mem::take(&mut *queue.lock().unwrap_or_else(|e| e.into_inner()));
        if left.is_empty() {
            return;
        }
        let t = self.config.settings.language.strings();
        for note in left {
            if let Some(id) = note.edit.as_deref().and_then(|id| Uuid::parse_str(id).ok()) {
                if notes_mut(cx).set_text(id, &note.text, note.append) {
                    let title = notes(cx).find(&id.to_string()).map(|(_, title)| title).unwrap_or_default();
                    self.claude_notice(t.claude_note_edited, title, super::notices::Lead::Note(id));
                }
                continue;
            }
            let id = notes_mut(cx).add(&note.text, note.folder.as_deref());
            let title = md::title_of(&note.text).unwrap_or_default();
            let body = match &note.folder {
                Some(folder) => format!("{title}\n{folder}"),
                None => title.to_owned(),
            };
            self.claude_notice(t.claude_note, body, super::notices::Lead::Note(id));
        }
        cx.refresh_windows();
    }

    /// The island's notes: the folders at the top, the notes in no folder, the bin.
    pub(super) fn notes_island(&self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let n = notes(cx);
        let open = self.page == Some(super::Page::Notes);
        let entries = n.entries(t);
        let shown: Vec<bool> = entries.iter().map(|(e, ..)| open && n.entry_shown(*e)).collect();
        let renaming = self.notes_ui.as_ref().and_then(|u| u.rename.as_ref().map(|(id, f, _)| (*id, f.clone())));
        let shortcut = self.config.settings.shortcuts.toggle_notes.label();
        let heading = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .pt(px(4.))
            .px(px(4.))
            .child(div().flex_1().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(g.muted).child(t.notes.to_uppercase()))
            .child(super::island::small_button(g, "notes-plus", "plus").tooltip(super::tree::tooltip(format!("{}  ({shortcut})", t.notes_toggle))).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    let act = |a: Action| PaneAction::Notes(NotesAct::Do(a));
                    this.menu = Some(Menu::new(ev.position, vec![MenuEntry::item_owned(t.notes_new.to_owned(), act(Action::NewNote)), MenuEntry::item_owned(t.notes_new_folder.to_owned(), act(Action::NewFolder))]));
                    cx.stop_propagation();
                    cx.notify();
                }),
            ));
        let rows: Vec<AnyElement> = entries
            .into_iter()
            .zip(shown)
            .enumerate()
            .map(|(k, ((entry, name, count), active))| {
                let accent = g.accent;
                let glyph = match entry {
                    Entry::Note(_) => "file-text",
                    Entry::Place(Place::Trash) => "trash",
                    Entry::Place(_) => "folder",
                };
                let field = match entry {
                    Entry::Place(Place::Folder(Some(id))) => renaming.as_ref().filter(|(r, _)| *r == id).map(|(_, f)| f.clone()),
                    _ => None,
                };
                let row = div()
                    .id(("notes-row", k))
                    .h(px(34.))
                    .flex_none()
                    .rounded(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(g.picked).border_1().border_color(g.edge))
                    .when(!active, |d| d.hover(|s| s.bg(g.hover)))
                    .child(icon(glyph, 15., if active { g.accent } else { g.muted }))
                    .child(match field {
                        Some(f) => div().flex_1().px(px(6.)).py(px(2.)).rounded(px(6.)).bg(g.hover).border_1().border_color(g.accent).text_size(px(13.)).child(f).into_any_element(),
                        None => div().flex_1().min_w_0().text_size(px(13.)).text_color(if active { g.text } else { g.muted }).whitespace_nowrap().overflow_hidden().text_ellipsis().child(name).into_any_element(),
                    })
                    .when(count > 0, |d| d.child(div().text_size(px(11.5)).text_color(g.muted).child(count.to_string())));
                match entry {
                    Entry::Note(id) => row
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.notes_action(NotesAct::Do(Action::Open(id)), window, cx)))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                let act = |a: Action| PaneAction::Notes(NotesAct::Do(a));
                                this.menu = Some(Menu::new(ev.position, vec![MenuEntry::item_owned(t.notes_open.to_owned(), act(Action::Open(id))), MenuEntry::item_owned(t.duplicate.to_owned(), act(Action::Duplicate(id))), MenuEntry::Separator, MenuEntry::item_owned(t.notes_delete.to_owned(), act(Action::Trash(id)))]));
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                    Entry::Place(place) => row
                        .drag_over::<DraggedNote>(move |s, _, _, _| s.border_1().border_color(accent).bg(with_alpha_hsla(accent, 0.12)))
                        .on_drop(cx.listener(move |this, d: &DraggedNote, window, cx| {
                            let action = match place {
                                Place::Folder(f) => Action::Move(d.0, f),
                                Place::Trash => Action::Trash(d.0),
                            };
                            this.notes_action(NotesAct::Do(action), window, cx);
                        }))
                        .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                            let action = match place {
                                Place::Folder(Some(id)) if ev.click_count() >= 2 => Action::RenameFolder(id),
                                _ => Action::Place(place),
                            };
                            this.notes_action(NotesAct::Do(action), window, cx);
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                this.notes_place_menu(place, ev.position, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .into_any_element(),
                }
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .flex_1()
            .min_h_0()
            .child(heading)
            .child(div().id("notes-island").flex().flex_col().gap(px(2.)).flex_1().min_h_0().overflow_y_scroll().children(rows))
            .into_any_element()
    }
}

#[allow(dead_code)]
fn _relative() -> gpui::DefiniteLength {
    relative(1.)
}
