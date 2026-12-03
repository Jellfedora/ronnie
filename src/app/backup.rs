//! The export, import and automatic backup windows (the work itself: crate::backup).

pub(super) use crate::backup::*;

use super::*;

/// The export or import window.
pub(super) enum BackupDialog {
    Export { secrets: bool, password: String, again: String, error: Option<String> },
    Import { path: PathBuf, manifest: Manifest, password: String, error: Option<String> },
    Exported(PathBuf),
    /// Choosing the automatic backup's password.
    AutoPassword { password: String, again: String, error: Option<String> },
}

fn password_field(ui: &mut Ui, text: &mut String, hint: &str) -> egui::Response {
    ui.add(egui::TextEdit::singleline(text).password(true).hint_text(hint).desired_width(f32::INFINITY).margin(Vec2::new(6.0, 5.0)))
}

/// A password to choose, typed twice: whether it will do, and whether Enter confirmed it.
pub(super) fn new_password(ui: &mut Ui, theme: &crate::theme::Theme, t: &Strings, password: &mut String, again: &mut String) -> (bool, bool) {
    password_field(ui, password, t.backup_password);
    let last = password_field(ui, again, t.backup_password_again);
    let problem = if password.chars().count() < MIN_PASSWORD {
        Some(t.backup_password_short.replace("{n}", &MIN_PASSWORD.to_string()))
    } else if password != again {
        (!again.is_empty()).then(|| t.backup_password_mismatch.to_owned()).or(Some(String::new()))
    } else {
        None
    };
    if let Some(p) = problem.as_ref().filter(|p| !p.is_empty() && (!password.is_empty())) {
        ui.label(egui::RichText::new(p).size(12.0).color(theme.ansi[3]));
    }
    let entered = problem.is_none() && last.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    (problem.is_none(), entered)
}

/// The question asked once at launch: whether to turn the automatic backup on, and how.
pub(super) struct BackupAsk {
    folder: Option<PathBuf>,
    every: config::BackupEvery,
    on_close: bool,
    keep: u32,
    secrets: bool,
    password: String,
    again: String,
    error: Option<String>,
}

impl Default for BackupAsk {
    fn default() -> Self {
        let d = config::AutoBackup::default();
        Self { folder: None, every: d.every, on_close: d.on_close, keep: d.keep, secrets: false, password: String::new(), again: String::new(), error: None }
    }
}

impl App {
    /// Asks where to write the export, and writes it (`password`: to seal the passwords and keys).
    pub(super) fn export_config(&mut self, password: Option<&str>) -> Result<Option<PathBuf>, String> {
        let dir = config::config_dir().ok_or("no config folder")?;
        let default = format!("ronnie-config-{}.zip", chrono::Local::now().format("%Y%m%d"));
        let Some(out) = rfd::FileDialog::new().set_file_name(default).add_filter("zip", &["zip"]).save_file() else { return Ok(None) };
        let (manifest, secrets) = self.snapshot(password.is_some());
        write_export(&dir, &out, &manifest, secrets.as_ref().zip(password))?;
        crate::log::info(&format!("configuration exported to {}", out.display()));
        Ok(Some(out))
    }

    /// The configuration written to disk as it is now, and what an export of it holds: its manifest,
    /// and the passwords and SSH keys if `secrets`.
    fn snapshot(&mut self, secrets: bool) -> (Manifest, Option<Secrets>) {
        // What is on disk is what goes: the session and the settings as they are now.
        self.sync();
        let tabs = self.tabs.len() + self.others.iter().map(|o| o.tabs.len()).sum::<usize>();
        snapshot(&self.config, tabs, secrets)
    }

    /// Starts writing today's automatic backup, if it is on (and none is being written).
    pub(super) fn auto_backup(&mut self) {
        if self.read_only || self.auto_backup.job.is_some() || self.config.settings.auto_backup.folder.is_none() {
            return;
        }
        self.sync();
        let tabs = self.tabs.len() + self.others.iter().map(|o| o.tabs.len()).sum::<usize>();
        self.auto_backup.job = start_auto(&self.config, tabs);
    }

    /// Takes in a backup written, and starts one when due (looked at every few minutes).
    pub(super) fn auto_backup_poll(&mut self, ctx: &egui::Context) {
        if self.auto_backup.job.as_ref().is_some_and(|j| j.is_finished()) {
            let done = self.auto_backup.job.take().map(|j| j.join().unwrap_or_else(|_| Err("panic".to_owned())));
            self.auto_backup_done(done);
        }
        let Some(folder) = self.config.settings.auto_backup.folder.clone() else {
            self.auto_backup.seen = None;
            self.auto_backup.last = None;
            return;
        };
        if self.auto_backup.checked.is_some_and(|c| c.elapsed() < AUTO_EVERY) {
            return;
        }
        self.auto_backup.checked = Some(std::time::Instant::now());
        ctx.request_repaint_after(AUTO_EVERY);
        if self.auto_backup.seen.as_ref() != Some(&folder) {
            self.auto_backup.last = last_auto(&folder);
            self.auto_backup.seen = Some(folder.clone());
        }
        if auto_due(&folder, self.config.settings.auto_backup.every) {
            self.auto_backup();
        }
    }

    fn auto_backup_done(&mut self, done: Option<Result<PathBuf, String>>) {
        match done {
            Some(Ok(path)) => {
                crate::log::info(&format!("automatic backup written to {}", path.display()));
                self.auto_backup.last = Some((chrono::Local::now(), path));
                self.auto_backup.error = None;
            }
            Some(Err(e)) => {
                crate::log::error(&format!("automatic backup: {e}"));
                // Told once, not at each try.
                if self.auto_backup.error.is_none() {
                    self.error = Some(format!("{} : {e}", self.t().auto_backup_failed));
                }
                self.auto_backup.error = Some(e);
            }
            None => {}
        }
    }

    /// Ronnie closes: the backup of the configuration as it is left, waited for (if asked).
    pub(super) fn auto_backup_on_exit(&mut self) {
        if let Some(job) = self.auto_backup.job.take() {
            let _ = job.join();
        }
        if !self.config.settings.auto_backup.on_close {
            return;
        }
        self.auto_backup();
        if let Some(Ok(Err(e))) = self.auto_backup.job.take().map(|j| j.join()) {
            crate::log::error(&format!("automatic backup: {e}"));
        }
    }

    /// Replaces the whole configuration by the export at `path`, then restarts. An error (a wrong
    /// password, a damaged file) changes nothing.
    pub(super) fn import_config(&mut self, path: &Path, manifest: &Manifest, password: &str) -> Result<(), String> {
        // Read first: a wrong password or a damaged file changes nothing.
        prepare(path, manifest, password, self.t())?;
        // As a reset: nothing written by this instance any more, the current files moved aside.
        self.sync();
        self.read_only = true;
        self.config_writable = false;
        import(path, manifest, password, self.t())?;
        self.relaunch_replaced();
        Ok(())
    }

    /// Whether to back the configuration up automatically, asked once (after the tour and the question
    /// about Claude's memory): turned on or "not now" answers it for good; closed, it is asked again at
    /// the next launch.
    pub(super) fn backup_ask_window(&mut self, ctx: &egui::Context) {
        let t = self.t();
        let theme = self.theme.clone();
        let Some(ask) = &mut self.backup_ask else { return };
        let (mut yes, mut no) = (false, false);
        let frame = Frame::popup(&ctx.global_style()).inner_margin(22.0).fill(theme.chrome_bg).corner_radius(14.0).stroke(Stroke::new(1.0, theme.tab_hover));
        let modal = egui::Modal::new(egui::Id::new("backup-ask")).frame(frame).backdrop_color(Color32::from_black_alpha(170)).show(ctx, |ui| {
            ui.set_width(460.0);
            let muted = |text: &str, size: f32| egui::Label::new(egui::RichText::new(text).size(size).color(theme.text_muted)).wrap();
            let heading = |ui: &mut Ui, text: &str| {
                ui.add_space(12.0);
                ui.label(egui::RichText::new(text).size(13.5).strong().color(theme.text));
                ui.add_space(4.0);
            };
            let button = |text: &str| egui::Button::new(egui::RichText::new(text).size(13.0)).corner_radius(6.0).min_size(Vec2::new(0.0, 28.0));
            ui.label(egui::RichText::new(t.backup_ask_title).size(19.0).strong().color(theme.text));
            ui.add_space(8.0);
            ui.add(muted(t.backup_ask_body, 13.5));

            heading(ui, t.backup_ask_folder);
            ui.horizontal(|ui| {
                if ui.add(button(if ask.folder.is_some() { t.auto_backup_change } else { t.auto_backup_choose })).clicked()
                    && let Some(folder) = rfd::FileDialog::new().pick_folder()
                {
                    ask.folder = Some(folder);
                }
                if let Some(folder) = &ask.folder {
                    ui.add(egui::Label::new(egui::RichText::new(crate::ssh::display_path(folder)).monospace().size(12.0)).truncate());
                }
            });

            heading(ui, t.backup_ask_every);
            ui.horizontal(|ui| {
                for every in config::BackupEvery::ALL {
                    let label = egui::RichText::new(every_label(t, every)).size(13.0);
                    if ui.add(egui::Button::selectable(ask.every == every, label).min_size(Vec2::new(0.0, 28.0)).corner_radius(6.0)).clicked() {
                        ask.every = every;
                    }
                }
            });
            ui.checkbox(&mut ask.on_close, t.auto_backup_on_close);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(t.auto_backup_keep).size(13.0));
                ui.add(egui::DragValue::new(&mut ask.keep).range(1..=30));
            });

            heading(ui, t.backup_secrets);
            ui.checkbox(&mut ask.secrets, t.backup_ask_secrets);
            let password_ok = if ask.secrets {
                ui.add(muted(t.auto_backup_password_desc, 12.0));
                ui.add_space(4.0);
                new_password(ui, &theme, t, &mut ask.password, &mut ask.again).0
            } else {
                true
            };
            if let Some(e) = &ask.error {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(format!("⚠  {e}")).size(12.5).color(theme.ansi[1]));
            }
            ui.add_space(12.0);
            ui.add(muted(t.backup_ask_later, 12.0));
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ready = ask.folder.is_some() && password_ok;
                let primary = egui::Button::new(egui::RichText::new(t.backup_ask_yes).size(13.5).color(Color32::WHITE)).fill(theme.accent).corner_radius(6.0).min_size(Vec2::new(90.0, 30.0));
                if ui.add_enabled(ready, primary).clicked() {
                    yes = true;
                }
                if ui.add(egui::Button::new(egui::RichText::new(t.backup_ask_no).size(13.5)).corner_radius(6.0).min_size(Vec2::new(90.0, 30.0))).clicked() {
                    no = true;
                }
            });
        });
        if yes {
            let saved = if ask.secrets { ssh::save_password(AUTO_PASSWORD_ID, &ask.password).map_err(|e| format!("{} : {e}", t.keychain_failed)) } else { Ok(()) };
            if let Err(e) = saved {
                ask.error = Some(e);
                return;
            }
            self.config.settings.auto_backup = config::AutoBackup { folder: ask.folder.clone(), every: ask.every, on_close: ask.on_close, keep: ask.keep, password_saved: ask.secrets, asked: true };
            self.auto_backup.check_now();
        }
        if no {
            self.config.settings.auto_backup.asked = true;
        }
        if yes || no {
            self.save_config();
        }
        if yes || no || modal.should_close() {
            self.backup_ask = None;
            self.focus_terminal = true;
        }
    }

    /// The export or import window.
    pub(super) fn backup_window(&mut self, ctx: &egui::Context) {
        let t = self.t();
        let theme = self.theme.clone();
        let Some(dialog) = &mut self.backup else { return };
        let (mut close, mut export, mut import, mut auto_password) = (false, None, false, None);
        let frame = Frame::popup(&ctx.global_style()).inner_margin(20.0).fill(theme.chrome_bg);
        let button = |text: &str, fill: Option<Color32>| {
            let label = egui::RichText::new(text).size(13.5);
            let b = egui::Button::new(if fill.is_some() { label.color(theme.bg) } else { label }).corner_radius(6.0).min_size(Vec2::new(96.0, 30.0));
            if let Some(fill) = fill { b.fill(fill) } else { b }
        };
        let new_password = |ui: &mut Ui, password: &mut String, again: &mut String| new_password(ui, &theme, t, password, again);
        let modal = egui::Modal::new(egui::Id::new("backup")).frame(frame).show(ctx, |ui| {
            ui.set_width(460.0);
            match dialog {
                BackupDialog::Export { secrets, password, again, error } => {
                    ui.label(egui::RichText::new(t.backup_export_title).size(17.0).strong());
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(t.backup_export_desc).size(12.5).color(theme.text_muted));
                    ui.add_space(12.0);
                    ui.checkbox(secrets, t.backup_secrets);
                    let ok = if *secrets {
                        ui.label(egui::RichText::new(t.backup_secrets_hint).size(12.0).color(theme.text_muted));
                        ui.add_space(4.0);
                        let (ok, entered) = new_password(ui, password, again);
                        if entered {
                            export = Some(Some(password.clone()));
                        }
                        ok
                    } else {
                        true
                    };
                    if let Some(e) = error {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(format!("⚠  {e}")).size(12.5).color(theme.ansi[1]));
                    }
                    ui.add_space(14.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(ok, button(t.backup_export, Some(theme.accent))).clicked() {
                            export = Some(secrets.then(|| password.clone()));
                        }
                        if ui.add(button(t.cancel, None)).clicked() {
                            close = true;
                        }
                    });
                }
                BackupDialog::Import { manifest, password, error, .. } => {
                    ui.label(egui::RichText::new(t.backup_import_title).size(17.0).strong());
                    ui.add_space(6.0);
                    let date = chrono::DateTime::from_timestamp(manifest.created, 0).map(|d| d.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string()).unwrap_or_default();
                    ui.label(egui::RichText::new(t.backup_import_from.replace("{date}", &date).replace("{os}", os_name(&manifest.os)).replace("{version}", &manifest.version)).size(13.0));
                    let counts = t
                        .backup_import_counts
                        .replace("{hosts}", &manifest.hosts.to_string())
                        .replace("{dbs}", &manifest.databases.to_string())
                        .replace("{profiles}", &manifest.profiles.to_string())
                        .replace("{tabs}", &manifest.tabs.to_string());
                    ui.label(egui::RichText::new(counts).size(12.5).color(theme.text_muted));
                    ui.add_space(10.0);
                    egui::Frame::NONE.fill(theme.ansi[3].gamma_multiply(0.12)).corner_radius(6.0).inner_margin(10.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(egui::RichText::new(format!("⚠  {}", t.backup_import_warning)).size(12.5));
                        if manifest.other_os() {
                            ui.add_space(4.0);
                            ui.label(egui::RichText::new(t.backup_import_other_os.replace("{os}", os_name(&manifest.os))).size(12.5));
                        }
                    });
                    ui.add_space(10.0);
                    if manifest.secrets {
                        let field = password_field(ui, password, t.backup_password);
                        if password.is_empty() && error.is_none() {
                            field.request_focus();
                        }
                        if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            import = true;
                        }
                    } else {
                        ui.label(egui::RichText::new(t.backup_import_no_secrets).size(12.5).color(theme.text_muted));
                    }
                    if let Some(e) = error {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(format!("⚠  {e}")).size(12.5).color(theme.ansi[1]));
                    }
                    ui.add_space(14.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ready = !manifest.secrets || !password.is_empty();
                        if ui.add_enabled(ready, button(t.backup_import_button, Some(theme.ansi[1]))).clicked() {
                            import = true;
                        }
                        if ui.add(button(t.cancel, None)).clicked() {
                            close = true;
                        }
                    });
                }
                BackupDialog::AutoPassword { password, again, error } => {
                    ui.label(egui::RichText::new(t.auto_backup_password_title).size(17.0).strong());
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(t.auto_backup_password_desc).size(12.5).color(theme.text_muted));
                    ui.add_space(12.0);
                    let (ok, entered) = new_password(ui, password, again);
                    if entered {
                        auto_password = Some(password.clone());
                    }
                    if let Some(e) = error {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(format!("⚠  {e}")).size(12.5).color(theme.ansi[1]));
                    }
                    ui.add_space(14.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(ok, button(t.auto_backup_password_save, Some(theme.accent))).clicked() {
                            auto_password = Some(password.clone());
                        }
                        if ui.add(button(t.cancel, None)).clicked() {
                            close = true;
                        }
                    });
                }
                BackupDialog::Exported(path) => {
                    ui.label(egui::RichText::new(format!("✔  {}", t.backup_exported)).size(17.0).strong());
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(egui::RichText::new(path.display().to_string()).monospace().size(12.0)).wrap());
                    ui.add_space(14.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(button(t.close, Some(theme.accent))).clicked() {
                            close = true;
                        }
                        if ui.add(button(t.open_location, None)).clicked() {
                            config::reveal(path);
                        }
                    });
                }
            }
        });
        if close || modal.should_close() {
            self.backup = None;
            return;
        }
        if let Some(password) = auto_password {
            match ssh::save_password(AUTO_PASSWORD_ID, &password) {
                Ok(()) => {
                    self.config.settings.auto_backup.password_saved = true;
                    self.save_config();
                    self.backup = None;
                }
                Err(e) => {
                    if let Some(BackupDialog::AutoPassword { error, .. }) = &mut self.backup {
                        *error = Some(format!("{} : {e}", t.keychain_failed));
                    }
                }
            }
        }
        if let Some(password) = export {
            match self.export_config(password.as_deref()) {
                Ok(Some(path)) => self.backup = Some(BackupDialog::Exported(path)),
                Ok(None) => {}
                Err(e) => {
                    if let Some(BackupDialog::Export { error, .. }) = &mut self.backup {
                        *error = Some(e);
                    }
                }
            }
        }
        if import {
            let Some(BackupDialog::Import { path, manifest, password, .. }) = self.backup.take() else { return };
            if let Err(e) = self.import_config(&path, &manifest, &password) {
                // Still running: a wrong password or a damaged file changed nothing.
                self.backup = Some(BackupDialog::Import { path, manifest, password: String::new(), error: Some(e) });
            }
        }
    }

    /// Asks for an export to import, and shows what it holds.
    pub(super) fn pick_import(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("zip", &["zip"]).pick_file() else { return };
        match read_manifest(&path, self.t()) {
            Ok(manifest) => self.backup = Some(BackupDialog::Import { path, manifest, password: String::new(), error: None }),
            Err(e) => self.error = Some(e),
        }
    }
}

