//! The backup: the settings page (export, import, the automatic backup, the reset), its windows
//! (the export's password, what an import holds, the backup password, the reset's warning), and the
//! question asked once at launch. The work itself: crate::backup.

use std::path::PathBuf;

use gpui::{AnyElement, BoxShadow, ClickEvent, Context, Entity, FontWeight, PathPromptOptions, SharedString, Window, div, point, prelude::*, px};

use super::{Shell, glass_panel, with_alpha_hsla};
use crate::backup::{AUTO_PASSWORD_ID, MIN_PASSWORD, Manifest};
use crate::config::{self, BackupEvery};
use crate::i18n::Strings;
use crate::ui::colors::Glass;
use crate::ui::field::{Field, FieldEvent};
use crate::ui::{Look, Shared};

/// A password chosen, typed twice.
pub(super) struct NewPassword {
    password: Entity<Field>,
    again: Entity<Field>,
}

impl NewPassword {
    fn new(t: &'static Strings, cx: &mut Context<Shell>) -> Self {
        Self { password: cx.new(|cx| Field::new(t.backup_password, cx).secret()), again: cx.new(|cx| Field::new(t.backup_password_again, cx).secret()) }
    }

    fn text(&self, cx: &gpui::App) -> String {
        self.password.read(cx).text().to_owned()
    }

    /// What's wrong with it (an empty text: not typed again yet); None: it will do.
    fn problem(&self, t: &Strings, cx: &gpui::App) -> Option<String> {
        let (password, again) = (self.password.read(cx).text(), self.again.read(cx).text());
        if password.chars().count() < MIN_PASSWORD {
            Some(if password.is_empty() { String::new() } else { t.backup_password_short.replace("{n}", &MIN_PASSWORD.to_string()) })
        } else if password != again {
            Some(if again.is_empty() { String::new() } else { t.backup_password_mismatch.to_owned() })
        } else {
            None
        }
    }
}

/// The question asked once at launch.
pub(super) struct Ask {
    folder: Option<PathBuf>,
    every: BackupEvery,
    on_close: bool,
    keep: u32,
    secrets: bool,
    password: NewPassword,
    error: Option<String>,
}

pub(super) enum BackupDialog {
    Export { secrets: bool, password: NewPassword, error: Option<String> },
    Import { path: PathBuf, manifest: Manifest, password: Entity<Field>, error: Option<String> },
    Exported(PathBuf),
    AutoPassword { password: NewPassword, error: Option<String> },
    Reset,
    Ask(Box<Ask>),
    /// Whether Claude keeps a memory shared between its sessions (asked once, before the backup).
    Worklog,
}

/// Which button a field's Enter presses.
#[derive(Clone, Copy)]
enum Primary {
    Export,
    Import,
    AutoPassword,
}

impl Shell {
    fn open_backup(&mut self, dialog: BackupDialog, window: &mut Window, cx: &mut Context<Self>) {
        self.backup_subs.clear();
        let fields: Vec<(Entity<Field>, Primary)> = match &dialog {
            BackupDialog::Export { password, .. } => vec![(password.password.clone(), Primary::Export), (password.again.clone(), Primary::Export)],
            BackupDialog::AutoPassword { password, .. } => vec![(password.password.clone(), Primary::AutoPassword), (password.again.clone(), Primary::AutoPassword)],
            BackupDialog::Import { password, .. } => vec![(password.clone(), Primary::Import)],
            BackupDialog::Ask(ask) => vec![(ask.password.password.clone(), Primary::Export), (ask.password.again.clone(), Primary::Export)],
            _ => Vec::new(),
        };
        let ask = matches!(dialog, BackupDialog::Ask(_));
        for (field, primary) in &fields {
            let primary = *primary;
            self.backup_subs.push(cx.subscribe_in(field, window, move |this, _, ev: &FieldEvent, window, cx| {
                match ev {
                    FieldEvent::Submit { .. } if !ask => this.backup_primary(primary, window, cx),
                    FieldEvent::Cancel => this.close_backup(window, cx),
                    _ => {}
                }
                cx.notify();
            }));
        }
        match fields.first() {
            Some((first, _)) if !ask => window.focus(&first.read(cx).focus.clone()),
            // Nothing to type: the keys leave the terminals alone.
            _ => window.focus(&self.focus),
        }
        self.backup = Some(dialog);
        cx.notify();
    }

    pub(super) fn close_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The question at launch, closed: asked again next time.
        self.backup = None;
        self.backup_subs.clear();
        self.focus_pane(window, cx);
        cx.notify();
    }

    fn backup_primary(&mut self, primary: Primary, window: &mut Window, cx: &mut Context<Self>) {
        match primary {
            Primary::Export => self.export(window, cx),
            Primary::Import => self.import(window, cx),
            Primary::AutoPassword => self.save_auto_password(window, cx),
        }
    }

    /// Asked once at launch (the main window, a writing instance), unless set already.
    pub(super) fn ask_backup_at_launch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.config.settings.claude_worklog_asked && !cx.global::<Shared>().read_only && crate::claude::installed() {
            self.open_backup(BackupDialog::Worklog, window, cx);
            return;
        }
        let auto = &self.config.settings.auto_backup;
        if auto.asked || auto.folder.is_some() || cx.global::<Shared>().read_only {
            return;
        }
        let t = self.config.settings.language.strings();
        let d = config::AutoBackup::default();
        let ask = Ask { folder: None, every: d.every, on_close: d.on_close, keep: d.keep, secrets: false, password: NewPassword::new(t, cx), error: None };
        self.open_backup(BackupDialog::Ask(Box::new(ask)), window, cx);
    }

    /// Asks where to write the export, then writes it.
    fn export(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(BackupDialog::Export { secrets, password, .. }) = &self.backup else { return };
        let password = if *secrets {
            if password.problem(t, cx).is_some() {
                return;
            }
            Some(password.text(cx))
        } else {
            None
        };
        let dir = directories::UserDirs::new().and_then(|d| d.download_dir().map(|p| p.to_path_buf())).or_else(dirs_home).unwrap_or_default();
        let name = format!("ronnie-config-{}.zip", chrono::Local::now().format("%Y%m%d"));
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(out))) = rx.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.save_for_exit(cx);
                let shared = cx.global_mut::<Shared>();
                let errors = shared.save();
                let (manifest, sealed) = crate::backup::snapshot(&shared.config, shared.open_tabs(), password.is_some());
                this.errors.extend(errors);
                let written = config::config_dir().ok_or_else(|| "no config folder".to_owned()).and_then(|dir| crate::backup::write_export(&dir, &out, &manifest, sealed.as_ref().zip(password.as_deref())));
                match written {
                    Ok(()) => {
                        crate::log::info(&format!("configuration exported to {}", out.display()));
                        this.backup_subs.clear();
                        this.backup = Some(BackupDialog::Exported(out));
                    }
                    Err(e) => {
                        if let Some(BackupDialog::Export { error, .. }) = &mut this.backup {
                            *error = Some(e);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks for an export to import, then shows what it holds.
    fn pick_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                let t = this.config.settings.language.strings();
                match crate::backup::read_manifest(&path, t) {
                    Ok(manifest) => {
                        let password = cx.new(|cx| Field::new(t.backup_password, cx).secret());
                        this.open_backup(BackupDialog::Import { path, manifest, password, error: None }, window, cx);
                    }
                    Err(e) => this.errors.push(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Replaces the whole configuration by the export, then restarts.
    fn import(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(BackupDialog::Import { path, manifest, password, .. }) = &self.backup else { return };
        let (path, manifest, typed) = (path.clone(), manifest.clone(), password.read(cx).text().to_owned());
        if manifest.secrets && typed.is_empty() {
            return;
        }
        // Read first: a wrong password or a damaged file changes nothing.
        if let Err(e) = crate::backup::prepare(&path, &manifest, &typed, t) {
            if let Some(BackupDialog::Import { error, password, .. }) = &mut self.backup {
                *error = Some(e);
                password.update(cx, |f, cx| f.set_text("", cx));
            }
            cx.notify();
            return;
        }
        // As a reset: every window's tabs written, then nothing more by this instance.
        self.save_for_exit(cx);
        let errors = cx.global_mut::<Shared>().save();
        self.errors.extend(errors);
        cx.global_mut::<Shared>().freeze();
        if let Err(e) = crate::backup::import(&path, &manifest, &typed, t) {
            if let Some(BackupDialog::Import { error, .. }) = &mut self.backup {
                *error = Some(e);
            }
            cx.notify();
            return;
        }
        self.relaunch_replaced(cx);
    }

    fn relaunch_replaced(&mut self, cx: &mut Context<Self>) {
        match cx.global_mut::<Shared>().relaunch_replaced() {
            Ok(()) => cx.quit(),
            Err(e) => {
                self.errors.push(format!("{e:#}"));
                cx.notify();
            }
        }
    }

    /// Erases every profile, host, setting, tab and history (and the saved passwords), then restarts.
    fn reset_everything(&mut self, cx: &mut Context<Self>) {
        for host in self.config.ssh.iter().filter(|h| h.password_saved) {
            crate::ssh::delete_password(host.id);
        }
        // Nothing may be written again before quitting (not even the session on exit).
        cx.global_mut::<Shared>().freeze();
        if let Err(e) = config::erase_all() {
            self.errors.push(format!("{e:#}"));
            cx.notify();
            return;
        }
        crate::log::info("configuration reset (moved to a backup directory)");
        self.relaunch_replaced(cx);
    }

    fn save_auto_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(BackupDialog::AutoPassword { password, .. }) = &self.backup else { return };
        if password.problem(t, cx).is_some() {
            return;
        }
        match crate::ssh::save_password(AUTO_PASSWORD_ID, &password.text(cx)) {
            Ok(()) => {
                self.config.settings.auto_backup.password_saved = true;
                self.close_backup(window, cx);
            }
            Err(e) => {
                if let Some(BackupDialog::AutoPassword { error, .. }) = &mut self.backup {
                    *error = Some(format!("{} : {e}", t.keychain_failed));
                }
            }
        }
        cx.notify();
    }

    /// The question at launch answered: turned on (as chosen), or « not now » for good.
    fn answer_ask(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(BackupDialog::Ask(ask)) = &mut self.backup else { return };
        if yes {
            if ask.folder.is_none() || (ask.secrets && ask.password.problem(t, cx).is_some()) {
                return;
            }
            if ask.secrets
                && let Err(e) = crate::ssh::save_password(AUTO_PASSWORD_ID, &ask.password.text(cx))
            {
                ask.error = Some(format!("{} : {e}", t.keychain_failed));
                cx.notify();
                return;
            }
            self.config.settings.auto_backup = config::AutoBackup { folder: ask.folder.clone(), every: ask.every, on_close: ask.on_close, keep: ask.keep, password_saved: ask.secrets, asked: true };
            cx.global_mut::<Shared>().auto_backup.check_now();
        } else {
            self.config.settings.auto_backup.asked = true;
        }
        self.close_backup(window, cx);
    }

    /// Claude's shared memory, turned on or not; then the backup's question.
    fn answer_worklog(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let s = &mut self.config.settings;
        if yes {
            match crate::claude::set_hooks(s.claude_notify, s.claude_context, true) {
                Ok(()) => s.claude_worklog = true,
                Err(e) => self.errors.push(e),
            }
        }
        self.config.settings.claude_worklog_asked = true;
        self.close_backup(window, cx);
        self.ask_backup_at_launch(window, cx);
    }

    /// A folder picked, then given to `then`.
    pub(super) fn pick_folder(&mut self, then: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(folder) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| {
                then(this, folder, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// « Backup » in the settings.
    pub(super) fn backup_page(&mut self, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use super::settings::{button, card, row, set, toggle};
        let pill = |id: &'static str, label: &'static str| div().id(id).px(px(14.)).py(px(6.)).rounded_full().bg(g.picked).text_size(px(13.)).cursor_pointer().hover(|s| s.bg(g.hover)).child(label);
        let danger = |id: &'static str, label: &'static str| div().id(id).px(px(14.)).py(px(6.)).rounded_full().border_1().border_color(crate::ui::colors::danger()).text_color(crate::ui::colors::danger()).text_size(px(13.)).cursor_pointer().child(label);
        let transfer = div()
            .flex()
            .gap(px(8.))
            .child(pill("backup-import", t.backup_import).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.pick_import(window, cx))))
            .child(pill("backup-export", t.backup_export).on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                let password = NewPassword::new(this.config.settings.language.strings(), cx);
                this.open_backup(BackupDialog::Export { secrets: true, password, error: None }, window, cx);
            })));
        let mut rows = vec![row(g, t.backup_row, Some(t.backup_desc), transfer)];
        let auto = self.config.settings.auto_backup.clone();
        match &auto.folder {
            None => rows.push(row(
                g,
                t.auto_backup_row,
                Some(t.auto_backup_desc),
                pill("auto-choose", t.auto_backup_choose).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.pick_folder(
                        |this, folder, cx| {
                            this.config.settings.auto_backup.folder = Some(folder);
                            this.config.settings.auto_backup.asked = true;
                            cx.global_mut::<Shared>().auto_backup.check_now();
                        },
                        cx,
                    )
                })),
            )),
            Some(folder) => {
                let desc = format!("{}\n{}", t.auto_backup_desc, crate::ssh::display_path(folder));
                rows.push(row(
                    g,
                    t.auto_backup_row,
                    Some(&desc),
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(danger("auto-off", t.auto_backup_off).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.config.settings.auto_backup.folder = None;
                            cx.notify();
                        })))
                        .child(pill("auto-change", t.auto_backup_change).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.pick_folder(
                                |this, folder, cx| {
                                    this.config.settings.auto_backup.folder = Some(folder);
                                    cx.global_mut::<Shared>().auto_backup.check_now();
                                },
                                cx,
                            )
                        }))),
                ));
                let every = BackupEvery::ALL.iter().map(|e| {
                    let e = *e;
                    (crate::backup::every_label(t, e).to_owned(), auto.every == e, set(move |s: &mut config::Settings| s.auto_backup.every = e))
                });
                rows.push(row(g, t.backup_ask_every, None, super::settings::choice(g, "auto-every", every, cx)));
                rows.push(row(g, t.auto_backup_on_close, None, toggle(g, "auto-close", auto.on_close, set(|s| s.auto_backup.on_close = !s.auto_backup.on_close), cx)));
                rows.push(row(
                    g,
                    t.auto_backup_keep,
                    Some(t.auto_backup_keep_desc),
                    super::settings::stepper(g, "auto-keep", auto.keep.to_string(), set(|s| s.auto_backup.keep = s.auto_backup.keep.saturating_sub(1).max(1)), set(|s| s.auto_backup.keep = (s.auto_backup.keep + 1).min(30)), cx),
                ));
                let secrets = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(auto.password_saved, |d| {
                        d.child(pill("auto-password-change", t.auto_backup_password_change).on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            let password = NewPassword::new(this.config.settings.language.strings(), cx);
                            this.open_backup(BackupDialog::AutoPassword { password, error: None }, window, cx);
                        })))
                    })
                    .child(
                        div()
                            .id("auto-secrets")
                            .w(px(42.))
                            .h(px(24.))
                            .rounded_full()
                            .p(px(3.))
                            .flex()
                            .when(auto.password_saved, |d| d.bg(g.accent).justify_end())
                            .when(!auto.password_saved, |d| d.bg(g.picked))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                if this.config.settings.auto_backup.password_saved {
                                    crate::ssh::delete_password(AUTO_PASSWORD_ID);
                                    this.config.settings.auto_backup.password_saved = false;
                                    cx.notify();
                                } else {
                                    let password = NewPassword::new(this.config.settings.language.strings(), cx);
                                    this.open_backup(BackupDialog::AutoPassword { password, error: None }, window, cx);
                                }
                            }))
                            .child(div().size(px(18.)).rounded_full().bg(if auto.password_saved { g.on_accent } else { g.text })),
                    );
                rows.push(row(g, t.backup_secrets, Some(t.auto_backup_secrets_desc), secrets));
                let state = &cx.global::<Shared>().auto_backup;
                let (status, failed) = match (&state.error, &state.last) {
                    (Some(e), _) => (format!("⚠  {e}"), true),
                    (None, Some((when, _))) => (t.auto_backup_last_at.replace("{date}", &when.format("%d/%m/%Y %H:%M").to_string()), false),
                    (None, None) => (t.auto_backup_none.to_owned(), false),
                };
                let last = state.last.as_ref().map(|(_, p)| p.clone());
                let running = state.running();
                let now = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(running, |d| d.child(div().text_size(px(12.5)).text_color(g.muted).child("…")))
                    .when(!running, |d| {
                        d.child(pill("auto-now", t.auto_backup_now).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            // With the settings as they are on this page.
                            this.share_config(cx);
                            cx.global_mut::<Shared>().auto_backup_start();
                            cx.notify();
                        })))
                    })
                    .when_some(last, |d, path| d.child(button(g, "auto-reveal", t.open_location.to_owned(), move |_, _, _| config::reveal(&path))));
                rows.push(row(g, t.auto_backup_last, (!failed).then_some(status.as_str()), now));
                if failed {
                    rows.push(div().pb(px(10.)).text_size(px(12.)).text_color(crate::ui::colors::danger()).child(status).into_any_element());
                }
            }
        }
        let reset = danger("reset", t.reset_button).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_backup(BackupDialog::Reset, window, cx)));
        vec![card(g, Some(t.backup_section), rows), card(g, Some(t.reset_section), vec![row(g, t.reset_row, Some(t.reset_desc), reset)])]
    }

    /// The open backup window, in the middle over a veil.
    pub(super) fn backup_box(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.backup.as_ref()?;
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let muted = |text: String| div().text_size(px(12.5)).text_color(g.muted).child(text).into_any_element();
        let warn = |text: String| div().text_size(px(12.5)).text_color(crate::ui::colors::danger()).child(format!("⚠  {text}")).into_any_element();
        let title = |text: String| div().text_size(px(17.)).font_weight(FontWeight::BOLD).child(text).into_any_element();
        let boxed = |f: &Entity<Field>| div().px(px(10.)).py(px(7.)).rounded(px(10.)).bg(g.picked).border_1().border_color(g.edge).text_size(px(13.)).child(f.clone()).into_any_element();
        let new_password = |p: &NewPassword, cx: &gpui::App| {
            let mut out = vec![boxed(&p.password), boxed(&p.again)];
            if let Some(problem) = p.problem(t, cx).filter(|p| !p.is_empty()) {
                out.push(div().text_size(px(12.)).text_color(gpui::yellow()).child(problem).into_any_element());
            }
            out
        };
        let btn = |id: &'static str, label: &'static str, kind: u8, enabled: bool| {
            let b = div().id(id).px(px(18.)).py(px(8.)).rounded_full().font_weight(FontWeight::SEMIBOLD).text_size(px(13.)).child(label).when(!enabled, |d| d.opacity(0.45)).when(enabled, |d| d.cursor_pointer());
            match kind {
                0 => b.bg(g.hover).border_1().border_color(g.edge),
                1 => b.bg(g.accent).text_color(g.on_accent),
                _ => b.bg(crate::ui::colors::danger()).text_color(gpui::white()),
            }
        };
        let cancel = btn("b-cancel", t.cancel, 0, true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.close_backup(window, cx)));
        let check = |id: &'static str, label: &'static str, on: bool, f: fn(&mut BackupDialog)| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .text_size(px(13.))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(d) = this.backup.as_mut() {
                        f(d);
                    }
                    cx.notify();
                }))
                .child(div().size(px(16.)).rounded(px(5.)).border_1().border_color(g.edge).when(on, |d| d.bg(g.accent).text_color(g.on_accent).flex().items_center().justify_center().text_size(px(11.)).child("✓")))
                .child(label)
                .into_any_element()
        };
        let mut body: Vec<AnyElement> = Vec::new();
        let mut buttons: Vec<AnyElement> = Vec::new();
        match dialog {
            BackupDialog::Export { secrets, password, error } => {
                body.push(title(t.backup_export_title.to_owned()));
                body.push(muted(t.backup_export_desc.to_owned()));
                body.push(check("b-secrets", t.backup_secrets, *secrets, |d| {
                    if let BackupDialog::Export { secrets, .. } = d {
                        *secrets = !*secrets;
                    }
                }));
                let ok = if *secrets {
                    body.push(muted(t.backup_secrets_hint.to_owned()));
                    body.extend(new_password(password, cx));
                    password.problem(t, cx).is_none()
                } else {
                    true
                };
                body.extend(error.clone().map(warn));
                buttons.push(cancel.into_any_element());
                buttons.push(btn("b-export", t.backup_export, 1, ok).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.export(window, cx))).into_any_element());
            }
            BackupDialog::Import { manifest, password, error, .. } => {
                body.push(title(t.backup_import_title.to_owned()));
                let date = chrono::DateTime::from_timestamp(manifest.created, 0).map(|d| d.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string()).unwrap_or_default();
                body.push(div().text_size(px(13.)).child(t.backup_import_from.replace("{date}", &date).replace("{os}", crate::backup::os_name(&manifest.os)).replace("{version}", &manifest.version)).into_any_element());
                let counts = t
                    .backup_import_counts
                    .replace("{hosts}", &manifest.hosts.to_string())
                    .replace("{dbs}", &manifest.databases.to_string())
                    .replace("{profiles}", &manifest.profiles.to_string())
                    .replace("{tabs}", &manifest.tabs.to_string());
                body.push(muted(counts));
                let mut note = div().p(px(10.)).rounded(px(10.)).bg(with_alpha_hsla(gpui::yellow(), 0.12)).flex().flex_col().gap(px(4.)).text_size(px(12.5)).child(format!("⚠  {}", t.backup_import_warning));
                if manifest.other_os() {
                    note = note.child(t.backup_import_other_os.replace("{os}", crate::backup::os_name(&manifest.os)));
                }
                body.push(note.into_any_element());
                if manifest.secrets {
                    body.push(boxed(password));
                } else {
                    body.push(muted(t.backup_import_no_secrets.to_owned()));
                }
                body.extend(error.clone().map(warn));
                let ready = !manifest.secrets || !password.read(cx).text().is_empty();
                buttons.push(cancel.into_any_element());
                buttons.push(btn("b-import", t.backup_import_button, 2, ready).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.import(window, cx))).into_any_element());
            }
            BackupDialog::AutoPassword { password, error } => {
                body.push(title(t.auto_backup_password_title.to_owned()));
                body.push(muted(t.auto_backup_password_desc.to_owned()));
                body.extend(new_password(password, cx));
                body.extend(error.clone().map(warn));
                let ok = password.problem(t, cx).is_none();
                buttons.push(cancel.into_any_element());
                buttons.push(btn("b-auto-save", t.auto_backup_password_save, 1, ok).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.save_auto_password(window, cx))).into_any_element());
            }
            BackupDialog::Exported(path) => {
                body.push(title(format!("✔  {}", t.backup_exported)));
                body.push(div().font_family(crate::ui::pane::mono_font()).text_size(px(12.)).child(path.display().to_string()).into_any_element());
                let path = path.clone();
                buttons.push(btn("b-reveal", t.open_location, 0, true).on_click(move |_, _, _| config::reveal(&path)).into_any_element());
                buttons.push(btn("b-close", t.close, 1, true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.close_backup(window, cx))).into_any_element());
            }
            BackupDialog::Reset => {
                body.push(div().text_size(px(17.)).font_weight(FontWeight::BOLD).text_color(crate::ui::colors::danger()).child(format!("⚠  {}", t.reset_title)).into_any_element());
                body.push(div().text_size(px(13.5)).child(t.reset_body).into_any_element());
                if let Some(dir) = config::config_dir() {
                    body.push(div().font_family(crate::ui::pane::mono_font()).text_size(px(11.5)).text_color(g.muted).child(dir.display().to_string()).into_any_element());
                }
                body.push(muted(t.reset_backup.to_owned()));
                buttons.push(cancel.into_any_element());
                buttons.push(btn("b-reset", t.reset_confirm, 2, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.reset_everything(cx))).into_any_element());
            }
            BackupDialog::Worklog => {
                body.push(div().text_size(px(19.)).font_weight(FontWeight::BOLD).child(t.worklog_ask_title).into_any_element());
                body.push(div().text_size(px(13.5)).text_color(g.muted).child(t.worklog_ask_body).into_any_element());
                body.push(muted(t.worklog_ask_private.to_owned()));
                buttons.push(btn("wl-no", t.worklog_ask_no, 0, true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.answer_worklog(false, window, cx))).into_any_element());
                buttons.push(btn("wl-yes", t.worklog_ask_yes, 1, true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.answer_worklog(true, window, cx))).into_any_element());
            }
            BackupDialog::Ask(ask) => {
                body.push(div().text_size(px(19.)).font_weight(FontWeight::BOLD).child(t.backup_ask_title).into_any_element());
                body.push(muted(t.backup_ask_body.to_owned()));
                let heading = |text: &'static str| div().pt(px(6.)).text_size(px(13.5)).font_weight(FontWeight::BOLD).child(text).into_any_element();
                body.push(heading(t.backup_ask_folder));
                body.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(btn("ask-folder", if ask.folder.is_some() { t.auto_backup_change } else { t.auto_backup_choose }, 0, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.pick_folder(
                                |this, folder, _| {
                                    if let Some(BackupDialog::Ask(ask)) = &mut this.backup {
                                        ask.folder = Some(folder);
                                    }
                                },
                                cx,
                            )
                        })))
                        .children(ask.folder.as_ref().map(|f| div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().font_family(crate::ui::pane::mono_font()).text_size(px(12.)).child(crate::ssh::display_path(f))))
                        .into_any_element(),
                );
                body.push(heading(t.backup_ask_every));
                let every: Vec<AnyElement> = BackupEvery::ALL
                    .into_iter()
                    .map(|e| {
                        let on = ask.every == e;
                        div()
                            .id(SharedString::from(format!("ask-every-{}", e.days())))
                            .px(px(12.))
                            .py(px(5.))
                            .rounded_full()
                            .text_size(px(12.5))
                            .cursor_pointer()
                            .when(on, |d| d.bg(g.accent).text_color(g.on_accent))
                            .when(!on, |d| d.bg(g.picked))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                if let Some(BackupDialog::Ask(ask)) = &mut this.backup {
                                    ask.every = e;
                                }
                                cx.notify();
                            }))
                            .child(crate::backup::every_label(t, e))
                            .into_any_element()
                    })
                    .collect();
                body.push(div().flex().gap(px(6.)).children(every).into_any_element());
                body.push(check("ask-close", t.auto_backup_on_close, ask.on_close, |d| {
                    if let BackupDialog::Ask(ask) = d {
                        ask.on_close = !ask.on_close;
                    }
                }));
                let step = |id: &'static str, glyph: &'static str, by: i32| {
                    div()
                        .id(id)
                        .size(px(24.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(g.picked)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(BackupDialog::Ask(ask)) = &mut this.backup {
                                ask.keep = (ask.keep as i32 + by).clamp(1, 30) as u32;
                            }
                            cx.notify();
                        }))
                        .child(glyph)
                };
                body.push(div().flex().items_center().gap(px(8.)).text_size(px(13.)).child(t.auto_backup_keep).child(step("ask-keep-down", "−", -1)).child(ask.keep.to_string()).child(step("ask-keep-up", "+", 1)).into_any_element());
                body.push(heading(t.backup_secrets));
                body.push(check("ask-secrets", t.backup_ask_secrets, ask.secrets, |d| {
                    if let BackupDialog::Ask(ask) = d {
                        ask.secrets = !ask.secrets;
                    }
                }));
                let password_ok = if ask.secrets {
                    body.push(muted(t.auto_backup_password_desc.to_owned()));
                    body.extend(new_password(&ask.password, cx));
                    ask.password.problem(t, cx).is_none()
                } else {
                    true
                };
                body.extend(ask.error.clone().map(warn));
                body.push(muted(t.backup_ask_later.to_owned()));
                let ready = ask.folder.is_some() && password_ok;
                buttons.push(btn("ask-no", t.backup_ask_no, 0, true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.answer_ask(false, window, cx))).into_any_element());
                buttons.push(btn("ask-yes", t.backup_ask_yes, 1, ready).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.answer_ask(true, window, cx))).into_any_element());
            }
        }
        Some(
            div()
                .id("backup-veil")
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(gpui::hsla(0., 0., 0., 0.4))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| this.close_backup(window, cx)))
                .child(
                    glass_panel(&g)
                        .id("backup-box")
                        .w(px(500.))
                        .max_h(gpui::relative(0.9))
                        .overflow_y_scroll()
                        .p(px(22.))
                        .rounded(px(24.))
                        .bg(with_alpha_hsla(g.panel, 0.97))
                        .shadow(vec![BoxShadow { color: gpui::hsla(0., 0., 0., 0.45), offset: point(px(0.), px(24.)), blur_radius: px(60.), spread_radius: px(0.) }])
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .children(body)
                        .child(div().flex().justify_end().gap(px(8.)).pt(px(8.)).children(buttons)),
                )
                .into_any_element(),
        )
    }
}

fn dirs_home() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf())
}
