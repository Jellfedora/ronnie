//! The week's recap (see `crate::recap`): the time counted where it goes while a window of Ronnie is in
//! front and in use, and each evening the day's section written into the week's note. As egui's
//! (app/recap.rs); its state is shared by the windows (`Shared::recap`).

use std::collections::HashMap;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gpui::{Context, Window};

use super::{Page, Shared, Shell};
use crate::recap::{self, Journal, Place, Report};
use crate::terminal::Terminal;

/// Without a key pressed or the mouse moved for this long, the time no longer counts.
const IDLE: Duration = Duration::from_secs(5 * 60);
/// Time between two frames counted at most: the window is drawn again at least this often while the
/// recap is on.
const TICK: Duration = Duration::from_secs(30);
/// The time counted goes into the journal by this much (seconds), the place looked at then.
const FLUSH: f64 = 5.0;
/// The days due looked for, and the journal saved, this often.
const CHECK_EVERY: Duration = Duration::from_secs(60);

pub struct Recap {
    journal: Journal,
    /// Each window's last frame, and whether it was in front then.
    frames: HashMap<u64, (Instant, bool)>,
    /// The last key or mouse move.
    pub input: Instant,
    /// Counted, not in the journal yet.
    pending: f64,
    dirty: bool,
    checked: Option<Instant>,
    /// A day's section being made (git and Claude read off the interface's thread).
    job: Option<JoinHandle<Report>>,
    /// The day whose section was asked from the settings: written now, again if it already was.
    forced: Option<chrono::NaiveDate>,
}

impl Default for Recap {
    fn default() -> Self {
        Self { journal: recap::load(), frames: HashMap::new(), input: Instant::now(), pending: 0.0, dirty: false, checked: None, job: None, forced: None }
    }
}

impl Recap {
    /// Today's section, now (from the settings).
    pub fn write_now(&mut self) {
        self.forced = Some(chrono::Local::now().date_naive());
        self.checked = None;
    }
}

impl Shell {
    /// At each frame of a window: the time since its last one counted, if it was in front and used;
    /// every minute, the days due written.
    pub(super) fn recap_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on = self.config.settings.recap.on && !cx.global::<Shared>().read_only;
        let place = self.recap_place(cx);
        let slot = self.slot;
        let focused = window.is_window_active();
        {
            let shared = cx.global_mut::<Shared>();
            let r = &mut shared.recap;
            if !on {
                // Turned on again later: counted from then, not from the last frame before.
                r.frames.clear();
                r.pending = 0.0;
            } else {
                let now = Instant::now();
                let last = r.frames.insert(slot, (now, focused));
                shared.waker.request_repaint_after(TICK);
                let r = &mut shared.recap;
                if let Some((then, was)) = last
                    && focused
                    && was
                    && r.input.elapsed() <= IDLE
                {
                    r.pending += (now - then).as_secs_f64().clamp(0.0, TICK.as_secs_f64() + 5.0);
                    if r.pending >= FLUSH {
                        let seconds = r.pending.round() as u32;
                        r.pending = 0.0;
                        if let Some(place) = place {
                            r.journal.add(chrono::Local::now().date_naive(), &place, seconds);
                            r.dirty = true;
                        }
                    }
                }
            }
        }
        self.recap_poll(cx);
    }

    /// Where this window's time goes: the SSH server or the database of the tab shown, or the project
    /// of its focused pane's folder. None on the other pages.
    fn recap_place(&self, cx: &gpui::App) -> Option<Place> {
        if self.page.is_some() || self.settings_page.is_some() {
            return None;
        }
        let tab = self.tabs.get(self.active)?;
        if let Some(host) = tab.ssh.and_then(|id| self.config.ssh.iter().find(|h| h.id == id)) {
            return Some(Place::Server(host.name.clone()));
        }
        if tab.show_files
            && let Some(db) = tab.db.and_then(|id| self.config.databases.iter().find(|d| d.id == id))
        {
            return Some(Place::Database(db.name.clone()));
        }
        let cwd = tab.panes.get(&tab.focused).and_then(|p| Terminal::cwd(&p.read(cx).term)).or_else(|| tab.cwds.get(&tab.focused).cloned())?;
        Some(Place::Project(crate::worklog::project_of(&cwd)))
    }

    /// Every minute: the journal saved, and the days due written into their week's note (one at a
    /// time, its section made in a thread).
    fn recap_poll(&mut self, cx: &mut Context<Self>) {
        let finished = {
            let r = &mut cx.global_mut::<Shared>().recap;
            if r.job.as_ref().is_some_and(|j| j.is_finished()) { r.job.take().map(JoinHandle::join) } else { None }
        };
        if let Some(Ok(report)) = finished {
            self.recap_write(report, cx);
            // The next day due right away (catching up after days closed).
            cx.global_mut::<Shared>().recap.checked = None;
        }
        let on = self.config.settings.recap.on && !cx.global::<Shared>().read_only;
        if !on || cx.global::<Shared>().recap.checked.is_some_and(|c| c.elapsed() < CHECK_EVERY) {
            return;
        }
        let rules = self.recap_rules();
        let hour = self.config.settings.recap.hour;
        let lang = self.config.settings.language;
        let shared = cx.global_mut::<Shared>();
        shared.waker.request_repaint_after(CHECK_EVERY);
        let waker = shared.waker.clone();
        let notes = &shared.notes;
        let r = &mut shared.recap;
        r.checked = Some(Instant::now());
        let now = chrono::Local::now().naive_local();
        let today = now.date();
        r.journal.seen(today);
        // Asked from the settings: today too, before the hour, again if it was written (until it is;
        // asked yesterday, before midnight: no more).
        if r.forced.is_some_and(|d| d != today) {
            r.forced = None;
        }
        // A week's note deleted, or the instructions changed: its days written again, whole.
        if r.journal.redo(today, &rules.text_key(), |id| notes.alive(id)) {
            r.dirty = true;
        }
        let mut due = r.journal.due(now, hour);
        if r.forced.is_some() && !due.contains(&today) {
            due.push(today);
        }
        if r.job.is_none()
            && let Some(date) = due.first().copied()
        {
            let day = r.journal.days.get(&recap::key(date)).cloned().unwrap_or_default();
            let journal = r.journal.clone();
            r.job = std::thread::Builder::new()
                .name("recap".into())
                .spawn(move || {
                    let mut report = recap::report(date, &day, lang, &rules);
                    report.total = recap::week_total(journal, &report, recap::week_start(date), lang, &rules);
                    waker.request_repaint();
                    report
                })
                .ok();
        }
        Self::recap_save(cx);
    }

    /// The user's instructions for the recap, with the saved tabs (their groups, their name) of each
    /// project, by which the user may name it.
    fn recap_rules(&self) -> recap::Rules {
        let text = self.config.settings.recap.rules.clone();
        if text.trim().is_empty() {
            return recap::Rules::default();
        }
        let t = self.config.settings.language.strings();
        let groups = &self.config.groups;
        let mut places = Vec::new();
        for profile in &self.config.profiles {
            let mut names = vec![profile.name(t.untitled).to_owned()];
            let mut group = groups.iter().find(|g| g.local && g.items.contains(&profile.id));
            // Up to the top of the section, a sub-group's parent before it (and no loop).
            while let Some(g) = group.filter(|_| names.len() < 16) {
                names.insert(0, g.name.clone());
                group = g.parent.and_then(|p| groups.iter().find(|g| g.id == p));
            }
            let place = names.join(" › ");
            for cwd in profile.tab.layout.cwds().into_iter().flatten() {
                let root = crate::worklog::project_of(&cwd).display().to_string();
                if !places.contains(&(root.clone(), place.clone())) {
                    places.push((root, place.clone()));
                }
            }
        }
        recap::Rules { text, places }
    }

    /// A day's section into its week's note (made if need be, in the "Récaps" folder), the week's
    /// total under it written again.
    fn recap_write(&mut self, mut report: Report, cx: &mut Context<Self>) {
        let lang = self.config.settings.language;
        let t = lang.strings();
        let hour = self.config.settings.recap.hour;
        let week = recap::week_start(report.date);
        let week_key = recap::key(week);
        let day_key = recap::key(report.date);
        let now = chrono::Local::now();
        let shared = cx.global_mut::<Shared>();
        let r = &mut shared.recap;
        let asked = r.forced == Some(report.date);
        if asked {
            r.forced = None;
        }
        r.dirty = true;
        let day = r.journal.days.entry(day_key.clone()).or_default();
        day.facts = Some(report.facts);
        // Today asked from the settings before the hour: written again at the hour, with the rest of
        // the day.
        if report.date < now.date_naive() || chrono::Timelike::hour(&now) >= hour {
            day.written_seconds = Some(day.seconds());
            day.written_on = Some(recap::key(now.date_naive()));
            r.journal.written.insert(day_key.clone());
        }
        // A day without anything done (Ronnie only open, a Saturday...) stays out of the note, unless
        // asked.
        if report.empty && !asked {
            Self::recap_save(cx);
            return;
        }
        let title = recap::title(week, lang);
        let total = std::mem::take(&mut report.total);
        let id = r.journal.notes.get(&week_key).copied();
        let (old_section, old_total) = (r.journal.sections.get(&day_key).cloned(), r.journal.totals.get(&week_key).cloned());
        let mut done = None;
        let id = shared.notes.recap_note(id, t.recap_folder, |text| {
            let upserted = recap::upsert(text, &title, &report.section, old_section.as_deref(), &total, old_total.as_deref());
            let text = upserted.text.clone();
            done = Some(upserted);
            text
        });
        let r = &mut shared.recap;
        r.journal.notes.insert(week_key.clone(), id);
        // Remembered as written, to be written again in place (what the user changed isn't).
        let mut notify = false;
        if let Some(done) = done {
            if done.section {
                r.journal.sections.insert(day_key, report.section);
                notify = true;
            }
            if done.total {
                r.journal.totals.insert(week_key, total);
            }
        }
        Self::recap_save(cx);
        if notify {
            self.recap_notify(id, report.date, &title, cx);
        }
        cx.refresh_windows();
    }

    /// A day's section written by Claude: told of (as the user likes notifications), a click opening
    /// the week's note.
    fn recap_notify(&mut self, note: uuid::Uuid, date: chrono::NaiveDate, week: &str, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let title = t.recap_notified.to_owned();
        let body = t.recap_notified_body.replace("{d}", &date.format("%d/%m").to_string()).replace("{w}", week);
        let style = self.config.settings.notify_style;
        if style.system() {
            crate::notify::send(&title, &body);
        }
        if style.in_app() {
            self.claude_notice(&title, body, super::notices::Lead::Note(note));
        }
        let _ = Page::Notes;
        cx.notify();
    }

    fn recap_save(cx: &mut Context<Self>) {
        let shared = cx.global_mut::<Shared>();
        if std::mem::take(&mut shared.recap.dirty) && !shared.read_only {
            recap::save(&shared.recap.journal);
        }
    }
}
