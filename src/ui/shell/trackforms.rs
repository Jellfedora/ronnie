//! The tracking's windows: a project made, profiles taken up as projects, a project's settings; time spent,
//! a quote, a counter, a planned task — their descriptions in Markdown (ui/noteedit.rs, compact), their
//! files (picked, dropped on the window, an image pasted), a small calendar under each day. As egui's
//! (app/track.rs's `track_windows`, app/trackui.rs's `track_page_windows`).

use ecolor::Color32;
use gpui::{AnyElement, BoxShadow, Context, ExternalPaths, FontWeight, MouseButton, SharedString, Window, div, point, prelude::*, px};
use uuid::Uuid;

use super::panebar::{Entry as MenuEntry, PaneAction};
use super::trackdata::{Done, spawn};
use super::trackpage::{Import, TrackAct, billing_color, billing_name, color_of, combo, env_name, files_of, hex_of, primary, quiet, status_color, status_name, text, track, typed};
use super::{Glass, Shell, glass_panel, with_alpha_hsla};
use crate::track::{self, Billing, Counter, Item, ItemInput, Project, Quote, Role, Status, Task, TaskInput, format_minutes as hm, show_day};
use crate::ui::colors::{self, hsla};
use crate::ui::noteedit::{NoteEditor, NoteEvent};

/// The window open.
pub(super) enum Form {
    New { color: Option<Color32>, profile: Option<Uuid> },
    Import(Import),
    Edit { id: String, color: Option<Color32>, profile: Option<Uuid>, archived: bool, confirm: bool, role: Role },
    /// Time spent (`editing`: an entry changed). `pending`: files sent while it is being made (joined to
    /// the project until then, to it once made).
    Entry { editing: Option<String>, pending: Vec<String>, billing: Billing, counter: Option<String>, quote: Option<String>, item: Option<String> },
    Quote { editing: Option<String>, pending: Vec<String> },
    Counter { editing: Option<String>, pending: Vec<String> },
    Item { editing: Option<String>, pending: Vec<String>, quote: Option<String>, parent: Option<String>, status: Status, env: Option<String> },
}

/// A window to open: it, its fields' texts (name, value), its description (when it has one).
pub(super) struct Opening(Form, Vec<(&'static str, String)>, Option<String>);

/// What a window's controls ask.
#[derive(Clone)]
pub(crate) enum FormAct {
    Submit,
    Cancel,
    Billing(Billing),
    Counter(Option<String>),
    Quote(Option<String>),
    Item(Option<String>),
    Status(Status),
    Env(Option<String>),
    Color(Option<Color32>),
    Profile(Option<Uuid>),
    /// A day's field written (from the calendar or a button), the calendar closed.
    Day(String, String),
    Duration(String),
    /// The calendar under a day's field opened (or closed).
    Picker(Option<String>),
    Month(i32),
    Archived,
    Confirm,
    ImportRow(usize),
    ImportSection(usize),
    Client(String),
}

impl Form {
    pub(super) fn new_project() -> Opening {
        Opening(Form::New { color: None, profile: None }, vec![("f-client", String::new()), ("f-name", String::new())], None)
    }

    /// The entry window, ready for `project`: today, its current counter (or the quote of `item`).
    pub(super) fn new_entry(p: &Project, quote: Option<String>, item: Option<String>) -> Opening {
        let quote = quote.or_else(|| item.as_ref().and_then(|i| p.items.iter().find(|x| &x.id == i)).and_then(|i| i.quote.clone()));
        let (billing, counter, quote) = match (quote, p.current_counter()) {
            (Some(q), _) => (Billing::Quote, None, Some(q)),
            (None, Some(c)) => (Billing::Counter, Some(c.id.clone()), None),
            (None, None) => (Billing::Maintenance, None, None),
        };
        Opening(Form::Entry { editing: None, pending: Vec::new(), billing, counter, quote, item }, vec![("f-day", show_day(&track::today())), ("f-dur", String::new()), ("f-requester", String::new())], Some(String::new()))
    }

    pub(super) fn entry_of(x: &Task) -> Opening {
        Opening(
            Form::Entry { editing: Some(x.id.clone()), pending: Vec::new(), billing: x.billing, counter: x.counter.clone(), quote: x.quote.clone(), item: x.item.clone() },
            vec![("f-day", show_day(&x.day)), ("f-dur", typed(x.minutes as u64)), ("f-requester", x.requester.clone().unwrap_or_default())],
            Some(x.label.clone()),
        )
    }

    pub(super) fn new_quote() -> Opening {
        Opening(Form::Quote { editing: None, pending: Vec::new() }, vec![("f-number", String::new()), ("f-label", String::new()), ("f-day", show_day(&track::today())), ("f-hours", String::new())], Some(String::new()))
    }

    pub(super) fn quote_of(q: &Quote) -> Opening {
        Opening(
            Form::Quote { editing: Some(q.id.clone()), pending: Vec::new() },
            vec![("f-number", q.number.clone().unwrap_or_default()), ("f-label", q.label.clone()), ("f-day", show_day(&q.day)), ("f-hours", q.minutes.map(typed).unwrap_or_default())],
            Some(q.note.clone().unwrap_or_default()),
        )
    }

    pub(super) fn new_counter(minutes: Option<u64>) -> Opening {
        Opening(Form::Counter { editing: None, pending: Vec::new() }, vec![("f-hours", minutes.map(typed).unwrap_or_default()), ("f-day", show_day(&track::today())), ("f-label", String::new())], None)
    }

    pub(super) fn counter_of(c: &Counter) -> Opening {
        Opening(Form::Counter { editing: Some(c.id.clone()), pending: Vec::new() }, vec![("f-hours", typed(c.minutes)), ("f-day", show_day(&c.day)), ("f-label", c.label.clone())], None)
    }

    pub(super) fn new_item(quote: Option<String>, parent: Option<String>) -> Opening {
        Opening(
            Form::Item { editing: None, pending: Vec::new(), quote, parent, status: Status::default(), env: None },
            vec![("f-title", String::new()), ("f-hours", String::new()), ("f-requested", show_day(&track::today())), ("f-due", String::new()), ("f-finished", String::new()), ("f-live", String::new()), ("f-requester", String::new()), ("f-progress", String::new()), ("f-comment", String::new())],
            Some(String::new()),
        )
    }

    /// The window for `i`, changed.
    pub(super) fn item_of(i: &Item) -> Opening {
        let day = |d: &Option<String>| d.as_deref().map(show_day).unwrap_or_default();
        Opening(
            Form::Item { editing: Some(i.id.clone()), pending: Vec::new(), quote: i.quote.clone(), parent: i.parent.clone(), status: i.status, env: i.env.clone() },
            vec![
                ("f-title", i.title.clone()),
                ("f-hours", i.minutes.map(typed).unwrap_or_default()),
                ("f-requested", day(&i.requested)),
                ("f-due", day(&i.due)),
                ("f-finished", day(&i.finished)),
                ("f-live", day(&i.live)),
                ("f-requester", i.requester.clone().unwrap_or_default()),
                ("f-progress", i.progress.map(|p| p.to_string()).unwrap_or_default()),
                ("f-comment", i.comment.clone().unwrap_or_default()),
            ],
            Some(i.body.clone().unwrap_or_default()),
        )
    }

    /// What its files are joined to once made (None: being made, joined to the project meanwhile).
    fn on_target(&self) -> Option<String> {
        match self {
            Form::Entry { editing, .. } => editing.as_ref().map(|e| format!("task:{e}")),
            Form::Quote { editing, .. } => editing.as_ref().map(|e| format!("quote:{e}")),
            Form::Counter { editing, .. } => editing.as_ref().map(|e| format!("counter:{e}")),
            Form::Item { editing, .. } => editing.as_ref().map(|e| format!("item:{e}")),
            _ => None,
        }
    }

    fn pending(&mut self) -> Option<&mut Vec<String>> {
        match self {
            Form::Entry { pending, .. } | Form::Quote { pending, .. } | Form::Counter { pending, .. } | Form::Item { pending, .. } => Some(pending),
            _ => None,
        }
    }
}

/// After making something: the files sent while it was written (joined to the project meanwhile) joined to
/// it — its id the one of `ids` not in `before`, `kind` its sort (`task`, `quote`...).
fn adopt(c: &track::Client, id: &str, made: Project, ids: impl Fn(&Project) -> Vec<String>, before: &[String], kind: &str, pending: &[String]) -> Result<Project, String> {
    if pending.is_empty() {
        return Ok(made);
    }
    let Some(new) = ids(&made).into_iter().find(|i| !before.contains(i)) else { return Ok(made) };
    for f in pending {
        c.move_file(id, f, &format!("{kind}:{new}"))?;
    }
    c.project(id)
}

fn field_label(g: &Glass, s: &str) -> gpui::Div {
    div().mt(px(10.)).mb(px(2.)).text_size(px(12.)).text_color(g.muted).child(s.to_owned())
}

impl Shell {
    /// A window opened: its fields made with their texts, its description's editor.
    pub(super) fn track_form_open(&mut self, opening: Opening, window: &mut Window, cx: &mut Context<Self>) {
        let Opening(form, texts, body) = opening;
        self.ensure_track_ui(cx);
        if let Some(ui) = self.track_ui.as_mut() {
            ui.fields.retain(|k, _| !k.starts_with("f-"));
            ui.form_error = None;
            ui.picker = None;
            ui.editor = None;
        }
        let t = self.config.settings.language.strings();
        for (key, value) in &texts {
            let placeholder = match *key {
                "f-day" | "f-requested" | "f-due" | "f-finished" | "f-live" => "jj/mm",
                "f-dur" => "1h30",
                "f-number" => "D-2026-12",
                "f-hours" => if matches!(form, Form::Item { .. }) { "4h" } else { "10" },
                "f-client" => t.track_client_hint,
                "f-label" if matches!(form, Form::Counter { .. }) => t.track_counter_hint,
                "f-title" => t.track_item_title_hint,
                "f-requester" => t.track_requester_hint,
                "f-progress" => "auto",
                "f-comment" => t.track_comment_hint,
                _ => "",
            };
            self.track_field(key, placeholder, cx);
            self.track_set(key, value, cx);
        }
        if let Some(body) = body {
            let hint = match form {
                Form::Entry { .. } => t.track_label_hint,
                Form::Quote { .. } => t.track_quote_note_hint,
                Form::Edit { .. } => t.track_note_hint,
                _ => t.track_item_body_hint,
            };
            self.track_form_editor(&body, hint, window, cx);
        }
        if let Some(ui) = self.track_ui.as_mut() {
            ui.form = Some(form);
        }
        if let Some((key, _)) = texts.first()
            && let Some((f, _)) = self.track_ui.as_ref().and_then(|u| u.fields.get(*key))
        {
            let focus = f.read(cx).focus.clone();
            window.focus(&focus);
        }
        cx.notify();
    }

    /// The description being written in the window.
    fn track_form_editor(&mut self, body: &str, hint: &str, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let source = {
            let images = track(cx).images.clone();
            std::rc::Rc::new(move |src: &str| images.lock().ok()?.get(src).cloned()) as std::rc::Rc<dyn Fn(&str) -> Option<Vec<u8>>>
        };
        let editor = cx.new(|cx| {
            let mut e = NoteEditor::compact(cx, body, false, hint);
            e.image_missing = t.notes_image_missing.into();
            e.image_source = Some(source);
            e
        });
        let sub = cx.subscribe_in(&editor, window, |this: &mut Self, _, ev: &NoteEvent, _, cx| match ev {
            NoteEvent::Pasted(file, png) => {
                let Some(id) = this.config.settings.track_selected.clone() else { return };
                let target = match this.track_ui.as_ref().and_then(|u| u.form.as_ref()) {
                    Some(Form::Edit { .. }) => "project".to_owned(),
                    Some(f) => f.on_target().unwrap_or_else(|| "project".to_owned()),
                    None => return,
                };
                this.track_pasted(&id, &target, file.clone(), png.clone(), cx);
                this.track_form_sent(vec![file.clone()]);
                cx.notify();
            }
            NoteEvent::Open(url) => {
                if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:") {
                    crate::terminal::links::open(url);
                }
            }
            _ => cx.notify(),
        });
        if let Some(ui) = self.track_ui.as_mut() {
            ui.editor = Some((editor, sub));
        }
    }

    /// Files sent for the window being made: kept, to join them to what it makes (or take them off).
    pub(super) fn track_form_sent(&mut self, sent: Vec<String>) {
        if let Some(f) = self.track_ui.as_mut().and_then(|u| u.form.as_mut())
            && f.on_target().is_none()
            && let Some(p) = f.pending()
        {
            p.extend(sent);
        }
    }

    pub(super) fn track_edit_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.config.settings.track_selected.as_ref().and_then(|id| track(cx).projects.get(id)).cloned() else { return };
        let form = Form::Edit { id: p.id.clone(), color: color_of(p.color.as_deref()), profile: self.config.settings.track_profiles.get(&p.id).copied(), archived: p.archived.is_some(), confirm: false, role: p.role };
        let body = p.role.manages().then(|| p.note.clone().unwrap_or_default());
        self.track_form_open(Opening(form, vec![("f-client", p.client.clone().unwrap_or_default()), ("f-name", p.name.clone())], body), window, cx);
    }

    fn track_form_close(&mut self, cx: &mut Context<Self>) {
        let id = self.config.settings.track_selected.clone().unwrap_or_default();
        let pending = self.track_ui.as_mut().and_then(|u| u.form.take()).and_then(|mut f| f.pending().map(std::mem::take)).unwrap_or_default();
        // A window closed without making what it wrote: the files sent for it taken off again.
        for file in pending {
            self.track_delete_file(&id, &file, cx);
        }
        if let Some(ui) = self.track_ui.as_mut() {
            ui.editor = None;
            ui.picker = None;
            ui.fields.retain(|k, _| !k.starts_with("f-"));
        }
    }

    fn form_mut(&mut self) -> Option<&mut Form> {
        self.track_ui.as_mut().and_then(|u| u.form.as_mut())
    }

    /// What a window's control asked.
    pub(super) fn track_form_act(&mut self, act: FormAct, p: Option<&Project>, window: &mut Window, cx: &mut Context<Self>) {
        let today = show_day(&track::today());
        match act {
            FormAct::Cancel => self.track_form_close(cx),
            FormAct::Submit => self.track_form_submit(p, cx),
            FormAct::Billing(b) => {
                if let Some(Form::Entry { billing, item, .. }) = self.form_mut() {
                    *billing = b;
                    if b != Billing::Quote {
                        *item = item.take().filter(|i| p.is_some_and(|p| p.items.iter().any(|x| &x.id == i && x.quote.is_none())));
                    }
                }
            }
            FormAct::Counter(c) => {
                if let Some(Form::Entry { counter, .. }) = self.form_mut() {
                    *counter = c;
                }
            }
            FormAct::Quote(q) => {
                if let Some(Form::Entry { quote, item, .. }) = self.form_mut() {
                    if *quote != q {
                        *item = None;
                    }
                    *quote = q;
                }
            }
            FormAct::Item(i) => {
                if let Some(Form::Entry { item, .. }) = self.form_mut() {
                    *item = i;
                }
            }
            FormAct::Status(s) => {
                let mut set = Vec::new();
                if let Some(Form::Item { status, env, .. }) = self.form_mut()
                    && *status != s
                {
                    *status = s;
                    if s == Status::Live && env.is_none() {
                        *env = Some("prod".to_owned());
                    }
                    // Finished, in production: their date today, unless already said.
                    if s.finished() {
                        set.push("f-finished");
                    }
                    if s == Status::Live {
                        set.push("f-live");
                    }
                }
                for key in set {
                    if self.track_text(key, cx).trim().is_empty() {
                        self.track_set(key, &today, cx);
                    }
                }
            }
            FormAct::Env(e) => {
                if let Some(Form::Item { env, .. }) = self.form_mut() {
                    *env = e;
                }
            }
            FormAct::Color(c) => {
                if let Some(Form::New { color, .. } | Form::Edit { color, .. }) = self.form_mut() {
                    *color = if *color == c { None } else { c };
                }
            }
            FormAct::Profile(pr) => {
                let t = self.config.settings.language.strings();
                let picked = pr.and_then(|id| self.config.profiles.iter().find(|p| p.id == id)).map(|p| (p.name(t.untitled).to_owned(), p.tab.color));
                let mut name_to = None;
                match self.form_mut() {
                    Some(Form::New { profile, color }) => {
                        let changed = *profile != pr;
                        *profile = pr;
                        // A profile picked: its name and color, unless typed already.
                        if changed && let Some((name, c)) = picked {
                            if color.is_none() {
                                *color = c;
                            }
                            name_to = Some(name);
                        }
                    }
                    Some(Form::Edit { profile, .. }) => *profile = pr,
                    _ => {}
                }
                if let Some(name) = name_to
                    && self.track_text("f-name", cx).trim().is_empty()
                {
                    self.track_set("f-name", &name, cx);
                }
            }
            FormAct::Day(key, value) => {
                self.track_set(&key, &value, cx);
                if let Some(ui) = self.track_ui.as_mut() {
                    ui.picker = None;
                }
            }
            FormAct::Duration(v) => self.track_set("f-dur", &v, cx),
            FormAct::Picker(key) => {
                use chrono::Datelike as _;
                let Some(ui) = self.track_ui.as_mut() else { return };
                match key {
                    Some(k) if ui.picker.as_ref().is_none_or(|(o, _)| *o != k) => {
                        let typed_day = ui.fields.get(&k).and_then(|(f, _)| track::parse_day(f.read(cx).text())).and_then(|d| chrono::NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok());
                        let at = typed_day.unwrap_or_else(|| chrono::Local::now().date_naive());
                        ui.picker = Some((k, at.with_day(1).unwrap_or(at)));
                    }
                    _ => ui.picker = None,
                }
            }
            FormAct::Month(by) => {
                if let Some((_, first)) = self.track_ui.as_mut().and_then(|u| u.picker.as_mut()) {
                    *first = if by < 0 { first.checked_sub_months(chrono::Months::new(1)) } else { first.checked_add_months(chrono::Months::new(1)) }.unwrap_or(*first);
                }
            }
            FormAct::Archived => {
                if let Some(Form::Edit { archived, .. }) = self.form_mut() {
                    *archived = !*archived;
                }
            }
            FormAct::Confirm => {
                if let Some(Form::Edit { confirm, id, .. }) = self.form_mut() {
                    if *confirm {
                        let id = id.clone();
                        self.track_form_close(cx);
                        spawn(cx, move |c| Done::Gone(c.delete(&id).map(|()| id)));
                    } else {
                        *confirm = true;
                    }
                }
            }
            FormAct::ImportRow(k) => {
                if let Some(Form::Import(i)) = self.form_mut()
                    && let Some(r) = i.rows.get_mut(k)
                {
                    r.1 = !r.1;
                }
            }
            FormAct::ImportSection(s) => {
                if let Some(Form::Import(i)) = self.form_mut()
                    && let Some(section) = i.sections.get(s)
                {
                    let all = section.all.iter().all(|k| i.rows[*k].1);
                    for k in section.all.clone() {
                        i.rows[k].1 = !all;
                    }
                }
            }
            FormAct::Client(c) => self.track_set("f-client", &c, cx),
        }
        let _ = window;
        cx.notify();
    }

    /// Whether the window may be sent as written.
    fn track_form_ready(&self, cx: &gpui::App) -> bool {
        let v = |k: &str| self.track_text(k, cx);
        let editor_text = self.track_ui.as_ref().and_then(|u| u.editor.as_ref()).map(|(e, _)| e.read(cx).text().to_owned()).unwrap_or_default();
        let day_ok = |k: &str| v(k).trim().is_empty() || track::parse_day(&v(k)).is_some();
        match self.track_ui.as_ref().and_then(|u| u.form.as_ref()) {
            Some(Form::New { .. }) => !v("f-name").trim().is_empty(),
            Some(Form::Import(i)) => i.rows.iter().any(|r| r.1),
            Some(Form::Edit { .. }) => true,
            Some(Form::Entry { .. }) => track::parse_duration(&v("f-dur")).is_some() && !editor_text.trim().is_empty(),
            Some(Form::Quote { .. }) => !v("f-label").trim().is_empty() && (v("f-hours").trim().is_empty() || track::parse_duration(&v("f-hours")).is_some()),
            Some(Form::Counter { .. }) => track::parse_duration(&v("f-hours")).is_some(),
            Some(Form::Item { .. }) => {
                let progress = v("f-progress");
                !v("f-title").trim().is_empty() && (v("f-hours").trim().is_empty() || track::parse_duration(&v("f-hours")).is_some()) && ["f-requested", "f-due", "f-finished", "f-live"].iter().all(|k| day_ok(k)) && (progress.trim().is_empty() || progress.trim().parse::<u8>().is_ok_and(|p| p <= 100))
            }
            None => false,
        }
    }

    /// The window sent: what it wrote made, or changed.
    fn track_form_submit(&mut self, p: Option<&Project>, cx: &mut Context<Self>) {
        if !self.track_form_ready(cx) {
            return;
        }
        let t = self.config.settings.language.strings();
        let vals: std::collections::HashMap<String, String> = self.track_ui.as_ref().map(|u| u.fields.iter().filter(|(k, _)| k.starts_with("f-")).map(|(k, (f, _))| (k.clone(), f.read(cx).text().to_owned())).collect()).unwrap_or_default();
        let v = |k: &str, _: &gpui::App| vals.get(k).map(|s| s.trim().to_owned()).unwrap_or_default();
        let body = self.track_ui.as_ref().and_then(|u| u.editor.as_ref()).map(|(e, _)| e.read(cx).text().trim().to_owned()).unwrap_or_default();
        let Some(form) = self.track_ui.as_mut().and_then(|u| u.form.take()) else { return };
        let id = p.map(|p| p.id.clone()).unwrap_or_default();
        let mut keep = None;
        let mut error = None;
        match form {
            Form::New { color, profile } => {
                let (name, client) = (v("f-name", cx), Some(v("f-client", cx)).filter(|c| !c.is_empty()));
                let color = color.map(hex_of);
                spawn(cx, move |c| Done::Made(vec![(c.create(&name, client.as_deref(), color.as_deref()), profile)]));
            }
            Form::Import(import) => {
                let rows: Vec<(Uuid, String, String, Option<String>)> = import
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.1)
                    .map(|(k, r)| {
                        let color = self.config.profiles.iter().find(|p| p.id == r.0).and_then(|p| p.tab.color).map(hex_of);
                        (r.0, r.2.clone(), vals.get(&format!("f-imp{k}")).unwrap_or(&r.3).trim().to_owned(), color)
                    })
                    .collect();
                spawn(cx, move |c| {
                    Done::Made(
                        rows.into_iter()
                            .map(|(pid, name, client, color)| {
                                let client = Some(client).filter(|c| !c.is_empty());
                                (c.create(&name, client.as_deref(), color.as_deref()), Some(pid))
                            })
                            .collect(),
                    )
                });
            }
            Form::Edit { id, color, profile, archived, role, .. } => {
                match profile {
                    Some(pr) => {
                        self.config.settings.track_profiles.insert(id.clone(), pr);
                    }
                    None => {
                        self.config.settings.track_profiles.remove(&id);
                    }
                }
                if role.manages() {
                    let fields = serde_json::json!({
                        "name": v("f-name", cx),
                        "client": Some(v("f-client", cx)).filter(|c| !c.is_empty()),
                        "color": color.map(hex_of),
                        "note": Some(body.clone()).filter(|n| !n.is_empty()),
                        "archived": archived,
                    });
                    self.track_write(cx, move |c| c.update(&id, fields));
                }
            }
            Form::Entry { editing, pending, billing, counter, quote, item } => {
                let checked = (|| -> Result<TaskInput, &'static str> {
                    let day = track::parse_day(&v("f-day", cx)).ok_or(t.track_bad_day)?;
                    let minutes = track::parse_duration(&v("f-dur", cx)).filter(|m| *m <= track::TASK_MAX).ok_or(t.track_bad_duration)?;
                    let input = TaskInput { day, label: body.clone(), minutes, billing, counter: (billing == Billing::Counter).then(|| counter.clone()).flatten(), quote: (billing == Billing::Quote).then(|| quote.clone()).flatten(), item: item.clone(), requester: Some(v("f-requester", cx).trim().to_owned()).filter(|r| !r.is_empty()) };
                    if (input.billing == Billing::Counter && input.counter.is_none()) || (input.billing == Billing::Quote && input.quote.is_none()) {
                        return Err(t.track_pick_charge);
                    }
                    Ok(input)
                })();
                match checked {
                    Ok(input) => {
                        let before: Vec<String> = p.map(|p| p.tasks.iter().map(|x| x.id.clone()).collect()).unwrap_or_default();
                        self.track_write(cx, move |c| match editing {
                            Some(task) => c.update_task(&id, &task, &input),
                            None => adopt(c, &id, c.add_task(&id, &input)?, |p| p.tasks.iter().map(|x| x.id.clone()).collect(), &before, "task", &pending),
                        });
                    }
                    Err(e) => {
                        error = Some(e.to_owned());
                        keep = Some(Form::Entry { editing, pending, billing, counter, quote, item });
                    }
                }
            }
            Form::Quote { editing, pending } => match track::parse_day(&v("f-day", cx)) {
                Some(day) => {
                    let (number, label, minutes, note) = (Some(v("f-number", cx)).filter(|n| !n.is_empty()), v("f-label", cx), track::parse_duration(&v("f-hours", cx)).map(u64::from), body.clone());
                    let before: Vec<String> = p.map(|p| p.quotes.iter().map(|x| x.id.clone()).collect()).unwrap_or_default();
                    self.track_write(cx, move |c| match editing {
                        Some(q) => c.update_quote(&id, &q, serde_json::json!({ "number": number, "label": label, "minutes": minutes, "day": day, "note": note })),
                        None => adopt(c, &id, c.add_quote_full(&id, number.as_deref(), &label, minutes, &day, Some(note.as_str()).filter(|n| !n.is_empty()))?, |p| p.quotes.iter().map(|x| x.id.clone()).collect(), &before, "quote", &pending),
                    });
                }
                None => {
                    error = Some(t.track_bad_day.to_owned());
                    keep = Some(Form::Quote { editing, pending });
                }
            },
            Form::Counter { editing, pending } => match (track::parse_day(&v("f-day", cx)), track::parse_duration(&v("f-hours", cx))) {
                (Some(day), Some(minutes)) => {
                    let label = v("f-label", cx);
                    let label = if label.is_empty() { t.track_counter_default.replace("{h}", &hm(minutes as i64)).replace("{d}", &show_day(&day)) } else { label };
                    let before: Vec<String> = p.map(|p| p.counters.iter().map(|x| x.id.clone()).collect()).unwrap_or_default();
                    self.track_write(cx, move |c| match editing {
                        Some(k) => c.update_counter(&id, &k, serde_json::json!({ "label": label, "minutes": minutes, "day": day })),
                        None => adopt(c, &id, c.add_counter(&id, &label, minutes as u64, &day)?, |p| p.counters.iter().map(|x| x.id.clone()).collect(), &before, "counter", &pending),
                    });
                }
                _ => {
                    error = Some(t.track_bad_day.to_owned());
                    keep = Some(Form::Counter { editing, pending });
                }
            },
            Form::Item { editing, pending, quote, parent, status, env } => {
                let day = |k: &str| track::parse_day(&v(k, cx));
                let opt = |k: &str| Some(v(k, cx)).filter(|s| !s.is_empty());
                let input = ItemInput {
                    title: v("f-title", cx),
                    body: Some(body.clone()).filter(|b| !b.is_empty()),
                    minutes: track::parse_duration(&v("f-hours", cx)).map(u64::from),
                    status,
                    requested: day("f-requested"),
                    due: day("f-due"),
                    finished: day("f-finished"),
                    live: day("f-live"),
                    requester: opt("f-requester"),
                    progress: v("f-progress", cx).parse::<u8>().ok().filter(|p| *p <= 100),
                    comment: opt("f-comment"),
                    env: env.clone(),
                };
                // A sub-task's quote unfolded, to see it.
                if let Some(q) = quote.as_ref().filter(|q| p.is_some_and(|p| p.quotes.iter().any(|x| &x.id == *q && x.closed.is_some())))
                    && let Some(ui) = self.track_ui.as_mut()
                {
                    ui.open_quotes.insert(q.clone());
                }
                let before: Vec<String> = p.map(|p| p.items.iter().map(|x| x.id.clone()).collect()).unwrap_or_default();
                self.track_write(cx, move |c| match editing {
                    Some(i) => c.update_item(
                        &id,
                        &i,
                        serde_json::json!({
                            "title": input.title, "body": input.body, "minutes": input.minutes, "status": input.status.word(),
                            "requested": input.requested, "due": input.due, "finished": input.finished, "live": input.live,
                            "requester": input.requester, "progress": input.progress, "comment": input.comment, "env": input.env,
                        }),
                    ),
                    None => adopt(c, &id, c.add_item(&id, quote.as_deref(), parent.as_deref(), &input)?, |p| p.items.iter().map(|x| x.id.clone()).collect(), &before, "item", &pending),
                });
            }
        }
        if let Some(ui) = self.track_ui.as_mut() {
            ui.form_error = error;
            if keep.is_some() {
                ui.form = keep;
            } else {
                ui.editor = None;
                ui.picker = None;
                ui.fields.retain(|k, _| !k.starts_with("f-"));
            }
        }
        cx.notify();
    }

    fn form_on(&self, act: FormAct, cx: &mut Context<Self>) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
        self.act_on(TrackAct::Form(act), cx)
    }

    /// A day's field, its calendar under it when open.
    fn day_field(&mut self, g: &Glass, key: &'static str, w: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let field = self.track_field(key, "jj/mm", cx);
        let picker = self.track_ui.as_ref().and_then(|u| u.picker.clone()).filter(|(k, _)| k == key);
        let mut wrap = div()
            .relative()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(super::dbpage::field_box(g, field).w(px(w)))
            .child(super::dbpage::icon_button(g, SharedString::from(format!("cal-{key}")), "calendar", "").on_click(self.form_on(FormAct::Picker(Some(key.to_owned())), cx)));
        if let Some((_, first)) = picker {
            use chrono::Datelike as _;
            let today = chrono::Local::now().date_naive();
            let picked = track::parse_day(&self.track_text(key, cx)).and_then(|d| chrono::NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok());
            let months: Vec<&str> = t.track_months.split('|').collect();
            let name = months.get(first.month0() as usize).copied().unwrap_or("");
            let mut chars = name.chars();
            let name: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
            let cell = |id: SharedString| div().id(id).w(px(30.)).h(px(26.)).flex().items_center().justify_center().rounded(px(6.)).text_size(px(12.));
            let mut cal = glass_panel(g)
                .absolute()
                .top(px(32.))
                .left_0()
                .p(px(8.))
                .rounded(px(10.))
                .bg(with_alpha_hsla(g.panel, 0.99))
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(cell("cal-prev".into()).cursor_pointer().hover(|s| s.bg(g.hover)).child("‹").on_click(self.form_on(FormAct::Month(-1), cx)))
                        .child(div().w(px(30. * 5.)).flex().justify_center().text_size(px(13.)).font_weight(FontWeight::BOLD).child(format!("{name} {}", first.year())))
                        .child(cell("cal-next".into()).cursor_pointer().hover(|s| s.bg(g.hover)).child("›").on_click(self.form_on(FormAct::Month(1), cx))),
                )
                .child(div().flex().children(t.track_weekdays.split('|').enumerate().map(|(k, w)| cell(SharedString::from(format!("wd-{k}"))).text_size(px(11.)).text_color(g.muted).child(w.chars().next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default()))));
            let skip = first.weekday().num_days_from_monday() as usize;
            let length = first.checked_add_months(chrono::Months::new(1)).map_or(31, |next| (next - first).num_days() as usize);
            for week in 0..(skip + length).div_ceil(7) {
                let mut row = div().flex();
                for col in 0..7 {
                    let n = week * 7 + col;
                    if n < skip || n >= skip + length {
                        row = row.child(div().w(px(30.)).h(px(26.)));
                        continue;
                    }
                    let date = first + chrono::Duration::days((n - skip) as i64);
                    let on = picked == Some(date);
                    row = row.child(
                        cell(SharedString::from(format!("day-{n}")))
                            .cursor_pointer()
                            .when(on, |d| d.bg(g.accent).text_color(g.on_accent))
                            .when(!on && col >= 5, |d| d.text_color(g.muted))
                            .when(!on && date == today, |d| d.border_1().border_color(g.accent))
                            .when(!on, |d| d.hover(|s| s.bg(g.hover)))
                            .child(date.day().to_string())
                            .on_click(self.form_on(FormAct::Day(key.to_owned(), show_day(&date.format("%Y-%m-%d").to_string())), cx)),
                    );
                }
                cal = cal.child(row);
            }
            wrap = wrap.child(gpui::deferred(cal).with_priority(1));
        }
        wrap.into_any_element()
    }

    /// A row of choices, the one picked filled (`colors`: its color when picked).
    fn seg_buttons(&self, g: &Glass, id: &'static str, items: Vec<(String, bool, Option<gpui::Hsla>, FormAct)>, min_w: f32, cx: &mut Context<Self>) -> gpui::Div {
        div().flex().flex_wrap().gap(px(4.)).children(items.into_iter().enumerate().map(|(k, (label, on, color, act))| {
            let fill = color.unwrap_or(g.accent);
            div()
                .id((id, k))
                .h(px(28.))
                .min_w(px(min_w))
                .px(px(10.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(px(12.5))
                .border_1()
                .border_color(if on { fill } else { g.edge })
                .when(on, |d| d.bg(fill).text_color(if color.is_some() { readable_on(fill) } else { g.on_accent }))
                .when(!on, |d| d.bg(g.hover).hover(|s| s.bg(g.picked)))
                .child(label)
                .on_click(self.form_on(act, cx))
        }))
    }

    fn color_row(&self, g: &Glass, color: Option<Color32>, cx: &mut Context<Self>) -> gpui::Div {
        div().flex().flex_wrap().gap(px(6.)).children(crate::theme::TAB_COLORS.iter().enumerate().map(|(k, c)| {
            let on = color == Some(*c);
            div().id(("track-color", k)).size(px(20.)).rounded_full().border_2().border_color(if on { g.text } else { gpui::transparent_black() }).flex().items_center().justify_center().cursor_pointer().child(div().size(px(14.)).rounded_full().bg(hsla(*c))).on_click(self.form_on(FormAct::Color(Some(*c)), cx))
        }))
    }

    fn profile_combo(&self, g: &Glass, profile: Option<Uuid>, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let said = profile.and_then(|id| self.config.profiles.iter().find(|p| p.id == id)).map_or(t.track_no_profile.to_owned(), |p| p.name(t.untitled).to_owned());
        let mut entries = vec![MenuEntry::Item { label: t.track_no_profile.to_owned(), hint: String::new(), enabled: true, action: PaneAction::Track(TrackAct::Form(FormAct::Profile(None))), checked: Some(profile.is_none()), mono: false }];
        entries.extend(self.config.profiles.iter().map(|p| MenuEntry::Item { label: p.name(t.untitled).to_owned(), hint: String::new(), enabled: true, action: PaneAction::Track(TrackAct::Form(FormAct::Profile(Some(p.id)))), checked: Some(profile == Some(p.id)), mono: false }));
        combo(g, "track-profile", &said).min_w(px(260.)).on_mouse_down(MouseButton::Left, self.menu_on(entries, cx)).into_any_element()
    }

    fn client_chips(&self, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let clients = track(cx).clients();
        if clients.is_empty() {
            return None;
        }
        let typed_client = self.track_text("f-client", cx);
        Some(
            div()
                .mt(px(4.))
                .flex()
                .flex_wrap()
                .gap(px(4.))
                .children(clients.into_iter().enumerate().map(|(k, c)| {
                    let on = typed_client == c;
                    div().id(("client-chip", k)).cursor_pointer().text_size(px(12.)).text_color(if on { g.accent } else { g.muted }).hover(|s| s.text_color(g.text)).child(if k > 0 { format!("·  {c}") } else { c.clone() }).on_click(self.form_on(FormAct::Client(c), cx))
                }))
                .into_any_element(),
        )
    }

    /// The files of the window: those joined to what it is, those sent for it, « Joindre ».
    fn form_files(&self, g: &Glass, p: &Project, form: &Form, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = self.config.settings.language.strings();
        let on_target = form.on_target();
        let pending: Vec<String> = match form {
            Form::Entry { pending, .. } | Form::Quote { pending, .. } | Form::Counter { pending, .. } | Form::Item { pending, .. } => pending.clone(),
            _ => Vec::new(),
        };
        let shown: Vec<&track::TrackFile> = p.files.iter().filter(|x| on_target.as_deref() == Some(x.on.as_str()) || pending.contains(&x.id)).collect();
        let target = on_target.unwrap_or_else(|| "project".to_owned());
        let _ = files_of;
        vec![field_label(g, t.track_files).into_any_element(), self.track_files_row(g, &shown, p.role.manages(), Some(target), cx).unwrap_or_else(|| div().into_any_element()), text(11., g.muted, t.track_files_hint).into_any_element()]
    }

    /// The window open, over the page.
    pub(super) fn track_form_view(&mut self, g: &Glass, p: Option<&Project>, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.config.settings.language.strings();
        let ready = self.track_form_ready(cx);
        let form = self.track_ui.as_mut()?.form.take()?;
        let error = self.track_ui.as_ref().and_then(|u| u.form_error.clone());
        let editor = self.track_ui.as_ref().and_then(|u| u.editor.as_ref()).map(|(e, _)| e.clone());
        let editor_box = |g: &Glass| editor.clone().map(|e| div().rounded(px(8.)).border_1().border_color(g.edge).bg(g.hover).child(e).into_any_element());
        let mut width = 640.0;
        let mut body = div().flex().flex_col();
        let mut ok_label = t.track_create;
        let mut danger: Option<AnyElement> = None;
        let fbox = |this: &mut Self, key: &str, w: Option<f32>, cx: &mut Context<Self>| {
            let f = this.track_field(key, "", cx);
            let b = super::dbpage::field_box(g, f);
            match w {
                Some(w) => b.w(px(w)),
                None => b.w_full(),
            }
        };
        let title = |s: &str| text(20., g.text, s.to_owned()).font_weight(FontWeight::BOLD);
        match &form {
            Form::New { color, profile } => {
                width = 460.0;
                body = body.child(title(t.track_new)).child(field_label(g, t.track_client)).child(fbox(self, "f-client", None, cx)).children(self.client_chips(g, cx)).child(field_label(g, t.track_project_name)).child(fbox(self, "f-name", None, cx)).child(field_label(g, t.track_profile)).child(self.profile_combo(g, *profile, cx)).child(field_label(g, t.track_color)).child(self.color_row(g, *color, cx));
            }
            Form::Import(import) => {
                width = 560.0;
                ok_label = "";
                body = body.child(title(t.track_import_title)).child(text(13., g.muted, t.track_import_body).mt(px(6.)));
                let mut list = div().id("import-list").mt(px(10.)).max_h(px(400.)).overflow_y_scroll().flex().flex_col().gap(px(2.));
                for (s, section) in import.sections.iter().enumerate() {
                    let indent = section.depth as f32 * 18.0;
                    // The group's box: all its profiles (sub-groups too), ticked or not.
                    let picked = section.all.iter().filter(|k| import.rows[**k].1).count();
                    let name = section.name.as_deref().unwrap_or(t.track_import_ungrouped);
                    list = list.child(
                        div()
                            .id(("import-sec", s))
                            .mt(px(if s == 0 { 0. } else { 6. }))
                            .pl(px(indent))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .cursor_pointer()
                            .child(super::dbpage::checkbox(g, picked == section.all.len(), picked > 0 && picked < section.all.len()))
                            .child(text(13.5, g.text, format!("{name}  ({})", section.all.len())).font_weight(FontWeight::BOLD))
                            .on_click(self.form_on(FormAct::ImportSection(s), cx)),
                    );
                    for &k in &section.own {
                        let (_, on, name, client) = &import.rows[k];
                        let key = format!("f-imp{k}");
                        let exists = self.track_ui.as_ref().is_some_and(|u| u.fields.contains_key(&key));
                        let field = self.track_field(&key, t.track_client, cx);
                        if !exists {
                            field.update(cx, |f, cx| f.set_text(client.clone(), cx));
                        }
                        list = list.child(
                            div()
                                .pl(px(indent + 22.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(div().id(("import-row", k)).flex().items_center().gap(px(8.)).flex_1().cursor_pointer().child(super::dbpage::checkbox(g, *on, false)).child(text(13., g.text, name.clone())).on_click(self.form_on(FormAct::ImportRow(k), cx)))
                                .child(super::dbpage::field_box(g, field).w(px(170.)).when(!on, |d| d.opacity(0.5))),
                        );
                    }
                }
                body = body.child(list);
                let n = import.rows.iter().filter(|r| r.1).count();
                danger = Some(primary(g, "import-go", &t.track_import_go.replace("{n}", &n.to_string())).when(n == 0, |d| d.opacity(0.5)).on_click(self.form_on(FormAct::Submit, cx)).into_any_element());
            }
            Form::Edit { color, profile, archived, confirm, role, .. } => {
                width = 560.0;
                ok_label = t.track_save;
                body = body.child(title(t.track_settings));
                if role.manages() {
                    body = body.child(field_label(g, t.track_client)).child(fbox(self, "f-client", None, cx)).children(self.client_chips(g, cx)).child(field_label(g, t.track_project_name)).child(fbox(self, "f-name", None, cx));
                }
                // The terminal profile: its tab opened from the project, Claude working in its folder.
                body = body.child(field_label(g, t.track_profile)).child(self.profile_combo(g, *profile, cx)).child(text(11., with_alpha_hsla(g.muted, 0.8), t.track_profile_hint).mt(px(2.)));
                if role.manages() {
                    body = body
                        .child(field_label(g, t.track_note))
                        .children(editor_box(g))
                        .child(field_label(g, t.track_color))
                        .child(self.color_row(g, *color, cx))
                        .child(div().id("track-archive").mt(px(10.)).flex().items_center().gap(px(8.)).cursor_pointer().child(super::dbpage::checkbox(g, *archived, false)).child(text(13., g.text, t.track_archive)).on_click(self.form_on(FormAct::Archived, cx)));
                }
                if *role == Role::Owner {
                    let label = if *confirm { t.track_delete_project_sure } else { t.track_delete_project };
                    danger = Some(
                        div()
                            .id("track-delete")
                            .h(px(28.))
                            .px(px(12.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(12.5))
                            .when(*confirm, |d| d.bg(hsla(super::trackpage::RED)).text_color(gpui::white()))
                            .when(!confirm, |d| d.text_color(hsla(super::trackpage::RED)).hover(|s| s.bg(g.hover)))
                            .child(label)
                            .on_click(self.form_on(FormAct::Confirm, cx))
                            .into_any_element(),
                    );
                }
            }
            Form::Entry { editing, billing, counter, quote, item, .. } => {
                let p = p?;
                ok_label = if editing.is_some() { t.track_save } else { t.track_add_task };
                let days = [track::today(), track::parse_day("hier").unwrap_or_default()];
                let typed_day = track::parse_day(&self.track_text("f-day", cx));
                let presets = [15u32, 30, 60, 120, 240, 420];
                let typed_minutes = track::parse_duration(&self.track_text("f-dur", cx));
                let day_seg = self.seg_buttons(g, "entry-days", vec![(t.track_today_word.to_owned(), typed_day.as_deref() == Some(days[0].as_str()), None, FormAct::Day("f-day".into(), show_day(&days[0]))), (t.track_yesterday.to_owned(), typed_day.as_deref() == Some(days[1].as_str()), None, FormAct::Day("f-day".into(), show_day(&days[1])))], 0., cx);
                let dur_seg = self.seg_buttons(g, "entry-durs", presets.iter().map(|m| (hm(*m as i64), typed_minutes == Some(*m), None, FormAct::Duration(typed(*m as u64)))).collect(), 0., cx);
                let dur_field = fbox(self, "f-dur", Some(70.), cx);
                body = body
                    .child(title(if editing.is_some() { t.track_edit_entry } else { t.track_log_time }))
                    .child(text(12., g.muted, format!("{} · {}", p.client.as_deref().unwrap_or(t.track_no_client), p.name)))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(24.))
                            .child(div().flex().flex_col().child(field_label(g, t.track_day)).child(div().flex().items_center().gap(px(6.)).child(self.day_field(g, "f-day", 100., cx)).child(day_seg)))
                            .child(div().flex().flex_col().child(field_label(g, t.track_duration)).child(div().flex().items_center().gap(px(6.)).child(dur_field).child(dur_seg)))
                            .child(div().flex().flex_col().child(field_label(g, t.track_requester)).child(fbox(self, "f-requester", Some(200.), cx))),
                    )
                    .child(field_label(g, t.track_charge))
                    .child(self.seg_buttons(g, "entry-billing", Billing::ALL.into_iter().map(|b| (billing_name(t, b).to_owned(), *billing == b, Some(billing_color(cx, b)), FormAct::Billing(b))).collect(), 110., cx));
                match billing {
                    Billing::Counter => {
                        let said = counter.as_ref().and_then(|c| p.counters.iter().find(|x| &x.id == c)).map_or(t.track_pick_counter.to_owned(), |c| format!("{}  ({})", c.label, t.track_left.replace("{h}", &hm(c.left()))));
                        let mut entries: Vec<MenuEntry> = p.counters.iter().filter(|c| c.closed.is_none() || counter.as_ref() == Some(&c.id)).map(|c| MenuEntry::Item { label: format!("{}  ({})", c.label, t.track_left.replace("{h}", &hm(c.left()))), hint: String::new(), enabled: true, action: PaneAction::Track(TrackAct::Form(FormAct::Counter(Some(c.id.clone())))), checked: Some(counter.as_ref() == Some(&c.id)), mono: false }).collect();
                        if p.counters.is_empty() {
                            entries.push(MenuEntry::Note(t.track_no_counter.to_owned()));
                        }
                        body = body.child(div().mt(px(8.)).child(combo(g, "entry-counter", &said).min_w(px(380.)).on_mouse_down(MouseButton::Left, self.menu_on(entries, cx))));
                    }
                    Billing::Quote => {
                        let said = quote.as_ref().and_then(|q| p.quotes.iter().find(|x| &x.id == q)).map_or(t.track_pick_quote.to_owned(), Quote::title);
                        let mut entries: Vec<MenuEntry> = p.quotes.iter().filter(|q| q.closed.is_none() || quote.as_ref() == Some(&q.id)).map(|q| MenuEntry::Item { label: q.title(), hint: String::new(), enabled: true, action: PaneAction::Track(TrackAct::Form(FormAct::Quote(Some(q.id.clone())))), checked: Some(quote.as_ref() == Some(&q.id)), mono: false }).collect();
                        if p.quotes.is_empty() {
                            entries.push(MenuEntry::Note(t.track_no_quotes.to_owned()));
                        }
                        body = body.child(div().mt(px(8.)).child(combo(g, "entry-quote", &said).min_w(px(380.)).on_mouse_down(MouseButton::Left, self.menu_on(entries, cx))));
                    }
                    _ => {}
                }
                // The planned task it was spent on: of the quote picked, or the project's own.
                let q = if *billing == Billing::Quote { quote.clone() } else { None };
                let options: Vec<(String, String)> = super::trackpage::walk_items(p, q.as_deref()).into_iter().map(|(i, depth)| (i.id.clone(), format!("{}{}", "    ".repeat(depth), i.title))).collect();
                if !options.is_empty() {
                    let said = item.as_ref().map_or(t.track_no_item.to_owned(), |i| p.item_path(i));
                    let mut entries = vec![MenuEntry::Item { label: t.track_no_item.to_owned(), hint: String::new(), enabled: true, action: PaneAction::Track(TrackAct::Form(FormAct::Item(None))), checked: Some(item.is_none()), mono: false }];
                    entries.extend(options.into_iter().map(|(iid, label)| MenuEntry::Item { checked: Some(item.as_ref() == Some(&iid)), label, hint: String::new(), enabled: true, action: PaneAction::Track(TrackAct::Form(FormAct::Item(Some(iid)))), mono: false }));
                    body = body.child(div().mt(px(6.)).flex().items_center().gap(px(8.)).child(text(12., g.muted, t.track_on_item)).child(combo(g, "entry-item", &said).min_w(px(380.)).on_mouse_down(MouseButton::Left, self.menu_on(entries, cx))));
                }
                body = body.child(field_label(g, t.track_description)).children(editor_box(g)).children(self.form_files(g, p, &form, cx));
            }
            Form::Quote { editing, .. } => {
                let p = p?;
                ok_label = if editing.is_some() { t.track_save } else { t.track_create };
                let (number, label) = (fbox(self, "f-number", Some(120.), cx), fbox(self, "f-label", Some(300.), cx));
                let hours = fbox(self, "f-hours", Some(80.), cx);
                body = body
                    .child(title(if editing.is_some() { t.track_edit_quote } else { t.track_new_quote }))
                    .child(div().flex().gap(px(12.)).child(div().flex().flex_col().child(field_label(g, t.track_quote_number)).child(number)).child(div().flex().flex_col().child(field_label(g, t.track_quote_label)).child(label)).child(div().flex().flex_col().child(field_label(g, t.track_day)).child(self.day_field(g, "f-day", 100., cx))))
                    .child(field_label(g, t.track_planned))
                    .child(div().flex().items_center().gap(px(8.)).child(hours).child(text(11.5, g.muted, t.track_planned_hint)))
                    .child(field_label(g, t.track_description))
                    .children(editor_box(g))
                    .children(self.form_files(g, p, &form, cx));
            }
            Form::Counter { editing, .. } => {
                let p = p?;
                width = 460.0;
                ok_label = if editing.is_some() { t.track_save } else { t.track_create };
                let hours = fbox(self, "f-hours", Some(90.), cx);
                let label = fbox(self, "f-label", None, cx);
                body = body
                    .child(title(if editing.is_some() { t.track_edit_counter } else { t.track_new_counter }))
                    .child(text(12., g.muted, t.track_counters_intro))
                    .child(div().flex().gap(px(12.)).child(div().flex().flex_col().child(field_label(g, t.track_hours)).child(hours)).child(div().flex().flex_col().child(field_label(g, t.track_since)).child(self.day_field(g, "f-day", 110., cx))))
                    .child(field_label(g, t.track_counter_label))
                    .child(label)
                    .children(self.form_files(g, p, &form, cx));
            }
            Form::Item { editing, quote, parent, status, env, .. } => {
                let p = p?;
                ok_label = if editing.is_some() { t.track_save } else { t.track_create };
                let head = match (editing, parent) {
                    (Some(_), _) => t.track_edit_item,
                    (None, Some(_)) => t.track_new_subtask,
                    (None, None) => t.track_new_item,
                };
                let mut place = quote.as_ref().and_then(|q| p.quotes.iter().find(|x| &x.id == q)).map_or(t.track_own_items.to_owned(), |q| format!("{} {}", t.track_bill_quote, q.title()));
                if let Some(parent) = parent {
                    place = format!("{place}  ›  {}", p.item_path(parent));
                }
                let title_f = fbox(self, "f-title", None, cx);
                let hours = fbox(self, "f-hours", Some(90.), cx);
                let statuses = self.seg_buttons(g, "item-status", Status::ALL.into_iter().map(|s| (status_name(s, t).to_owned(), *status == s, Some(status_color(s, g)), FormAct::Status(s))).collect(), 84., cx);
                let envs = self.seg_buttons(g, "item-env", std::iter::once((t.track_env_none.to_owned(), env.is_none(), None, FormAct::Env(None))).chain(track::ENVS.iter().map(|e| (env_name(e).to_owned(), env.as_deref() == Some(*e), None, FormAct::Env(Some((*e).to_owned()))))).collect(), 0., cx);
                let mut dates = div().flex().flex_wrap().gap(px(10.));
                for (label, key) in [(t.track_requested, "f-requested"), (t.track_due, "f-due"), (t.track_finished, "f-finished"), (t.track_live_on, "f-live")] {
                    dates = dates.child(div().flex().flex_col().child(field_label(g, label)).child(self.day_field(g, key, 92., cx)));
                }
                let (requester, progress, comment) = (fbox(self, "f-requester", Some(200.), cx), fbox(self, "f-progress", Some(48.), cx), fbox(self, "f-comment", None, cx));
                body = body
                    .child(title(head))
                    .child(text(12., g.muted, place))
                    .child(field_label(g, t.track_item_title))
                    .child(title_f)
                    .child(div().flex().gap(px(20.)).child(div().flex().flex_col().flex_none().child(field_label(g, t.track_estimate)).child(hours)).child(div().flex().flex_col().flex_1().child(field_label(g, t.track_status)).child(statuses)))
                    .child(field_label(g, t.track_env))
                    .child(envs)
                    .child(dates)
                    .child(div().flex().gap(px(12.)).child(div().flex().flex_col().child(field_label(g, t.track_requester)).child(requester)).child(div().flex().flex_col().child(field_label(g, t.track_progress)).child(div().flex().items_center().gap(px(4.)).child(progress).child(text(12., g.muted, "%")))).child(div().flex().flex_col().flex_1().child(field_label(g, t.track_comment)).child(comment)))
                    .child(field_label(g, t.track_description))
                    .children(editor_box(g))
                    .children(self.form_files(g, p, &form, cx));
            }
        }
        if let Some(e) = &error {
            body = body.child(text(12., colors::danger(), e.clone()).mt(px(8.)));
        }
        let mut footer = div().mt(px(18.)).flex().items_center().gap(px(8.));
        if !matches!(form, Form::Import(_)) {
            footer = footer.children(danger.take());
        }
        footer = footer.child(div().flex_1()).child(quiet(g, "form-cancel", t.track_cancel).on_click(self.form_on(FormAct::Cancel, cx)));
        if matches!(form, Form::Import(_)) {
            footer = footer.children(danger.take());
        } else {
            footer = footer.child(primary(g, "form-ok", ok_label).when(!ready, |d| d.opacity(0.5)).on_click(self.form_on(FormAct::Submit, cx)));
        }
        body = body.child(footer);
        // Files dropped on the window: sent to what it is, or (being made) to the project until it is.
        let droppable = form.pending_ref();
        if let Some(ui) = self.track_ui.as_mut() {
            ui.form = Some(form);
        }
        let panel = glass_panel(g)
            .id("track-form")
            .w(px(width + 48.))
            .max_h(gpui::relative(0.92))
            .overflow_y_scroll()
            .p(px(24.))
            .rounded(px(16.))
            .bg(with_alpha_hsla(g.panel, 0.98))
            .shadow(vec![BoxShadow { color: gpui::hsla(0., 0., 0., 0.45), offset: point(px(0.), px(24.)), blur_radius: px(60.), spread_radius: px(0.) }])
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                // A click beside the calendar closes it.
                if let Some(ui) = this.track_ui.as_mut()
                    && ui.picker.take().is_some()
                {
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .when(droppable, |d| {
                d.on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                    let Some(id) = this.config.settings.track_selected.clone() else { return };
                    let target = this.track_ui.as_ref().and_then(|u| u.form.as_ref()).and_then(Form::on_target).unwrap_or_else(|| "project".to_owned());
                    let sent = this.track_attach(&id, &target, paths.paths().to_vec(), cx);
                    this.track_form_sent(sent);
                    cx.notify();
                }))
            })
            .child(body);
        let _ = window;
        Some(div().id("track-veil").occlude().absolute().top_0().left_0().size_full().bg(gpui::hsla(0., 0., 0., 0.35)).flex().items_center().justify_center().on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.track_act(TrackAct::Form(FormAct::Cancel), window, cx))).child(panel).into_any_element())
    }
}

impl Form {
    /// Whether files may be dropped on it.
    fn pending_ref(&self) -> bool {
        matches!(self, Form::Entry { .. } | Form::Quote { .. } | Form::Counter { .. } | Form::Item { .. })
    }
}

/// White on a dark fill, nearly black on a light one (a pale yellow, a light green…).
fn readable_on(fill: gpui::Hsla) -> gpui::Hsla {
    let c = fill.to_rgb();
    let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let luminance = 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
    if luminance > 0.3 { gpui::hsla(0., 0., 0.1, 1.) } else { gpui::white() }
}
