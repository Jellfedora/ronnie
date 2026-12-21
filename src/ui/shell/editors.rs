//! The profile editor (name, color, each pane's folder, the saved commands) and the SSH host editor
//! (address, login, key, password, jump host, group, color, a connection test), over the window.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ecolor::Color32;
use gpui::{AnyElement, BoxShadow, ClickEvent, Context, Entity, FontWeight, PathPromptOptions, SharedString, Window, div, point, prelude::*, px};
use uuid::Uuid;

use super::{Shell, glass_panel, with_alpha_hsla};
use crate::config::GroupKind;
use crate::hostedit::{PuttyKey, checked_host};
use crate::i18n::Strings;
use crate::ssh::{self, SshAuth, SshHost};
use crate::ui::colors::{self, Glass};
use crate::ui::field::{Field, FieldEvent};
use crate::ui::{Look, Shared};

pub(super) struct ProfileEditor {
    id: Uuid,
    name: Entity<Field>,
    color: Option<Color32>,
    /// The folder of each pane, as typed.
    cwds: Vec<Entity<Field>>,
    commands: Vec<Entity<Field>>,
    new_command: Entity<Field>,
    error: Option<&'static str>,
}

pub(super) struct HostEditor {
    /// What isn't typed in a field: the login method, the key, the colors, the color.
    draft: SshHost,
    host: Entity<Field>,
    port: Entity<Field>,
    name: Entity<Field>,
    user: Entity<Field>,
    jump: Entity<Field>,
    start_dir: Entity<Field>,
    /// Typed path when the key is not one of those found in ~/.ssh.
    custom_key: Entity<Field>,
    keys: Vec<PathBuf>,
    /// The chosen key file, and where its OpenSSH copy stands if it is a PuTTY key.
    putty: Option<(PathBuf, PuttyKey)>,
    /// Passphrase typed to convert a protected PuTTY key (not saved).
    putty_pass: Entity<Field>,
    password: Entity<Field>,
    /// The password field was edited: save (or forget, if emptied) it on save.
    password_changed: bool,
    /// Password shown in clear (the saved one is loaded for that).
    reveal: bool,
    /// Sidebar group to put the host in (None: outside groups).
    group: Option<Uuid>,
    is_new: bool,
    error: Option<String>,
    testing: Option<ssh::Test>,
    tested: Option<Result<String, String>>,
    /// The drop-down list open: "auth" or "key".
    open_select: Option<&'static str>,
}

pub(super) enum Editor {
    Profile(ProfileEditor),
    Host(Box<HostEditor>),
    Db(Box<super::dbconn::DbConnEditor>),
}

/// What a field of an editor does on Enter.
#[derive(Clone, Copy)]
enum Enter {
    Save,
    AddCommand,
    ConvertKey,
}

impl HostEditor {
    fn draft(&self, cx: &gpui::App) -> SshHost {
        let text = |f: &Entity<Field>| f.read(cx).text().trim().to_owned();
        let some = |s: String| Some(s).filter(|s| !s.is_empty());
        let mut d = self.draft.clone();
        d.host = text(&self.host);
        d.name = text(&self.name);
        d.user = some(text(&self.user));
        d.jump = some(text(&self.jump));
        d.start_dir = some(text(&self.start_dir));
        d
    }

    fn checked(&self, t: &'static Strings, cx: &gpui::App) -> Result<SshHost, &'static str> {
        checked_host(&self.draft(cx), self.port.read(cx).text(), self.password.read(cx).text().is_empty(), self.password_changed, t)
    }

    /// The chosen key read again once it changed (a PuTTY key copied for ssh).
    fn check_key(&mut self, cx: &mut Context<Shell>) {
        if self.putty.as_ref().map(|(path, _)| path) != self.draft.identity_file.as_ref() {
            self.putty = self.draft.identity_file.clone().map(|path| {
                let state = PuttyKey::check(&path, None);
                (path, state)
            });
            self.putty_pass.update(cx, |f, cx| f.set_text("", cx));
        }
    }
}

fn field(placeholder: &str, text: &str, cx: &mut Context<Shell>) -> Entity<Field> {
    let placeholder = placeholder.to_owned();
    let text = text.to_owned();
    cx.new(|cx| {
        let mut f = Field::new(placeholder, cx);
        if !text.is_empty() {
            f.set_text(text, cx);
        }
        f
    })
}

impl Shell {
    /// The profile editor on profile `id`.
    pub(super) fn edit_profile(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        // An open profile tab has the latest layout: save it first.
        self.sync(cx);
        let Some(p) = self.config.profiles.iter().find(|p| p.id == id) else { return };
        let t = self.config.settings.language.strings();
        let (name, color, commands) = (p.tab.name.clone().unwrap_or_default(), p.tab.color, p.commands.clone());
        let cwds: Vec<String> = p.tab.layout.cwds().into_iter().map(|c| c.map(|c| c.display().to_string()).unwrap_or_default()).collect();
        let editor = ProfileEditor {
            id,
            name: field("", &name, cx),
            color,
            cwds: cwds.iter().map(|c| field("~", c, cx)).collect(),
            commands: commands.iter().map(|c| field("", c, cx)).collect(),
            new_command: field(t.commands_new, "", cx),
            error: None,
        };
        let first = editor.name.clone();
        self.open_editor(Editor::Profile(editor), window, cx);
        window.focus(&first.read(cx).focus.clone());
    }

    /// The host editor: on a host (`id`), or a new one (None).
    pub(super) fn edit_host(&mut self, id: Option<Uuid>, window: &mut Window, cx: &mut Context<Self>) {
        let (draft, is_new) = match id.and_then(|id| self.config.ssh.iter().find(|h| h.id == id)) {
            Some(h) => (h.clone(), false),
            None => (SshHost::blank(), true),
        };
        let group = self.config.groups.iter().find(|g| g.items.contains(&draft.id)).map(|g| g.id);
        self.open_host_editor(draft, is_new, group, None, window, cx);
    }

    /// The host editor on `draft`, with a password already typed (a copy of a host's).
    pub(super) fn open_host_editor(&mut self, mut draft: SshHost, is_new: bool, group: Option<Uuid>, password: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        draft.auth = Some(draft.auth_method());
        let keys = ssh::find_keys();
        let custom = draft.identity_file.as_ref().filter(|k| !keys.contains(k)).map(|k| ssh::display_path(k)).unwrap_or_default();
        let opt = |v: &Option<String>| v.clone().unwrap_or_default();
        let saved = draft.password_saved;
        let mut editor = HostEditor {
            host: field("exemple.com", &draft.host, cx),
            port: field("22", &draft.port.map(|p| p.to_string()).unwrap_or_default(), cx),
            name: field(if draft.host.is_empty() { "" } else { &draft.host }, &draft.name, cx),
            user: field("root", &opt(&draft.user), cx),
            jump: field(t.optional, &opt(&draft.jump), cx),
            start_dir: field(t.start_dir_hint, &opt(&draft.start_dir), cx),
            custom_key: field(&ssh::example_key_path(t.key_example), &custom, cx),
            putty_pass: cx.new(|cx| Field::new(t.key_password, cx).secret()),
            password: cx.new(|cx| Field::new(if saved { "••••••••" } else { "" }, cx).secret()),
            keys,
            putty: None,
            password_changed: false,
            reveal: false,
            group,
            is_new,
            error: None,
            testing: None,
            tested: None,
            open_select: None,
            draft,
        };
        if let Some(password) = password {
            editor.password.update(cx, |f, cx| f.set_text(password, cx));
            editor.password_changed = true;
        }
        editor.check_key(cx);
        let first = editor.host.clone();
        self.open_editor(Editor::Host(Box::new(editor)), window, cx);
        window.focus(&first.read(cx).focus.clone());
    }

    /// Shows an editor, its fields listened to.
    pub(super) fn open_editor(&mut self, editor: Editor, window: &mut Window, cx: &mut Context<Self>) {
        self.editor = Some(editor);
        self.listen_editor(window, cx);
        cx.notify();
    }

    /// Listens to every field of the editor (again after one was added or removed).
    fn listen_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor_subs.clear();
        let fields: Vec<(Entity<Field>, Enter, u8)> = match &self.editor {
            Some(Editor::Profile(e)) => {
                let mut out = vec![(e.name.clone(), Enter::Save, 1)];
                out.extend(e.cwds.iter().chain(&e.commands).map(|f| (f.clone(), Enter::Save, 0)));
                out.push((e.new_command.clone(), Enter::AddCommand, 0));
                out
            }
            Some(Editor::Host(e)) => vec![
                (e.host.clone(), Enter::Save, 2),
                (e.port.clone(), Enter::Save, 0),
                (e.name.clone(), Enter::Save, 0),
                (e.user.clone(), Enter::Save, 0),
                (e.custom_key.clone(), Enter::Save, 3),
                (e.putty_pass.clone(), Enter::ConvertKey, 0),
                (e.password.clone(), Enter::Save, 4),
                (e.jump.clone(), Enter::Save, 0),
                (e.start_dir.clone(), Enter::Save, 0),
            ],
            Some(Editor::Db(e)) => vec![
                (e.name.clone(), Enter::Save, 0),
                (e.host.clone(), Enter::Save, 2),
                (e.port.clone(), Enter::Save, 0),
                (e.user.clone(), Enter::Save, 0),
                (e.password.clone(), Enter::Save, 4),
                (e.database.clone(), Enter::Save, 0),
            ],
            None => Vec::new(),
        };
        // `role`: 1 the profile's name, 2 the host's address, 3 the key's path, 4 the password.
        for (f, enter, role) in fields {
            let sub = cx.subscribe_in(&f, window, move |this, f, ev: &FieldEvent, window, cx| {
                match ev {
                    FieldEvent::Submit { .. } => match enter {
                        Enter::Save => this.save_editor(window, cx),
                        Enter::AddCommand => this.add_command(window, cx),
                        Enter::ConvertKey => this.convert_key(cx),
                    },
                    FieldEvent::Cancel => this.close_editor(window, cx),
                    FieldEvent::Changed => {
                        let text = f.read(cx).text().trim().to_owned();
                        match &mut this.editor {
                            Some(Editor::Profile(e)) if role == 1 => e.error = None,
                            Some(Editor::Host(e)) => match role {
                                2 => e.name.update(cx, |n, _| n.set_placeholder(text)),
                                3 => {
                                    e.draft.identity_file = Some(PathBuf::from(text));
                                    e.check_key(cx);
                                }
                                4 => e.password_changed = true,
                                _ => {}
                            },
                            Some(Editor::Db(e)) => match role {
                                2 => e.name.update(cx, |n, _| n.set_placeholder(text)),
                                4 => e.password_changed = true,
                                _ => {}
                            },
                            _ => {}
                        }
                    }
                    _ => {}
                }
                cx.notify();
            });
            self.editor_subs.push(sub);
        }
    }

    pub(super) fn close_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor = None;
        self.editor_subs.clear();
        self.focus_pane(window, cx);
        cx.notify();
    }

    fn save_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.editor {
            Some(Editor::Profile(_)) => self.save_profile(window, cx),
            Some(Editor::Host(_)) => self.save_host(window, cx),
            Some(Editor::Db(_)) => self.save_db(window, cx),
            None => {}
        }
    }

    fn add_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Editor::Profile(e)) = &mut self.editor else { return };
        let command = e.new_command.read(cx).text().trim().to_owned();
        if command.is_empty() {
            return;
        }
        let new = field("", &command, cx);
        e.commands.push(new);
        e.new_command.update(cx, |f, cx| f.set_text("", cx));
        let keep = e.new_command.read(cx).focus.clone();
        self.listen_editor(window, cx);
        window.focus(&keep);
        cx.notify();
    }

    /// Applies the profile editor: to the profile, and to its tab when open.
    fn save_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Editor::Profile(e)) = &mut self.editor else { return };
        let t = self.config.settings.language.strings();
        let id = e.id;
        let name = e.name.read(cx).text().trim().to_owned();
        if let Err(err) = self.rename_profile(id, &name) {
            if let Some(Editor::Profile(e)) = &mut self.editor {
                e.error = Some(err);
            }
            cx.notify();
            return;
        }
        let Some(Editor::Profile(e)) = self.editor.take() else { return };
        let _ = t;
        let color = e.color;
        if let Some(p) = self.config.profiles.iter_mut().find(|p| p.id == id) {
            p.tab.color = color;
        }
        let cwds: Vec<Option<PathBuf>> = e.cwds.iter().map(|f| f.read(cx).text().trim().to_owned()).map(|c| (!c.is_empty()).then(|| ssh::expand_home(Path::new(&c)))).collect();
        let commands: Vec<String> = e.commands.iter().map(|f| f.read(cx).text().trim().to_owned()).filter(|c| !c.is_empty()).collect();
        if let Some(p) = self.config.profiles.iter_mut().find(|p| p.id == id) {
            p.tab.layout.set_cwds(&mut cwds.clone().into_iter());
            p.commands = commands;
        }
        // An open tab writes its own folders back into the profile: they change there too (for the
        // shells started from now on).
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.profile == Some(id)) {
            tab.color = color;
            for (leaf, cwd) in tab.layout.leaves().into_iter().zip(cwds) {
                match cwd {
                    Some(cwd) => tab.cwds.insert(leaf, cwd),
                    None => tab.cwds.remove(&leaf),
                };
            }
        }
        self.close_editor(window, cx);
    }

    /// Renames a profile (and its open tab). Refused when empty or used by another profile.
    pub(super) fn rename_profile(&mut self, id: Uuid, name: &str) -> Result<(), &'static str> {
        let t = self.config.settings.language.strings();
        let name = name.trim();
        if name.is_empty() {
            return Err(t.name_required);
        }
        if self.config.profiles.iter().any(|p| p.id != id && p.tab.name.as_deref() == Some(name)) {
            return Err(t.name_taken);
        }
        if let Some(p) = self.config.profiles.iter_mut().find(|p| p.id == id) {
            p.tab.name = Some(name.to_owned());
        }
        for tab in self.tabs.iter_mut().filter(|t| t.profile == Some(id)) {
            tab.name = Some(name.to_owned());
        }
        Ok(())
    }

    /// Converts a protected PuTTY key with the passphrase typed.
    fn convert_key(&mut self, cx: &mut Context<Self>) {
        let Some(Editor::Host(e)) = &mut self.editor else { return };
        let pass = e.putty_pass.read(cx).text().to_owned();
        let Some((path, PuttyKey::Locked { .. })) = &e.putty else { return };
        if pass.is_empty() {
            return;
        }
        let path = path.clone();
        let state = PuttyKey::check(&path, Some(pass));
        e.putty = Some((path, state));
        e.putty_pass.update(cx, |f, cx| f.set_text("", cx));
        cx.notify();
    }

    fn test_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(Editor::Host(e)) = &mut self.editor else { return };
        match e.checked(t, cx) {
            Ok(mut host) => {
                e.error = None;
                e.tested = None;
                // The password typed in the editor, saved or not yet.
                let typed = e.password_changed.then(|| e.password.read(cx).text().to_owned()).filter(|p| !p.is_empty());
                let typed = typed.filter(|_| matches!(host.auth_method(), SshAuth::Password | SshAuth::Key));
                if e.password_changed {
                    host.password_saved = typed.is_some();
                }
                let shared = cx.global::<Shared>();
                e.testing = Some(ssh::Test::start(&host, typed, &shared.askpass, &shared.waker));
                cx.spawn_in(window, async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_millis(150)).await;
                        let done = this.update(cx, |this, cx| {
                            let Some(Editor::Host(e)) = &mut this.editor else { return true };
                            let Some(test) = &e.testing else { return true };
                            match test.result.try_recv() {
                                Ok(outcome) => {
                                    e.tested = Some(outcome);
                                    e.testing = None;
                                    cx.notify();
                                    true
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => false,
                                Err(_) => {
                                    e.testing = None;
                                    cx.notify();
                                    true
                                }
                            }
                        });
                        if done.unwrap_or(true) {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(err) => e.error = Some(err.to_owned()),
        }
        cx.notify();
    }

    /// Validates and stores the host being edited, with its saved password.
    fn save_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(Editor::Host(e)) = &mut self.editor else { return };
        let mut host = match e.checked(t, cx) {
            Ok(host) => host,
            Err(err) => {
                e.error = Some(err.to_owned());
                cx.notify();
                return;
            }
        };
        let auth = host.auth_method();
        // Only the "saved password" and key methods keep one.
        if !matches!(auth, SshAuth::Password | SshAuth::Key) && host.password_saved {
            e.password.update(cx, |f, cx| f.set_text("", cx));
            e.password_changed = true;
        }
        let password = e.password.read(cx).text().to_owned();
        // A protected PuTTY key not converted yet: with the passphrase typed above, checked now.
        if let (SshAuth::Key, Some((path, PuttyKey::Locked { .. }))) = (auth, &e.putty) {
            if e.password_changed && !password.is_empty() {
                let path = path.clone();
                let state = PuttyKey::check(&path, Some(password.clone()));
                let wrong = matches!(state, PuttyKey::Locked { wrong: true });
                e.putty = Some((path, state));
                if wrong {
                    e.error = Some(t.putty_wrong_passphrase.to_owned());
                    cx.notify();
                    return;
                }
            }
        }
        if e.password_changed {
            if password.is_empty() {
                ssh::delete_password(host.id);
                host.password_saved = false;
            } else {
                match ssh::save_password(host.id, &password) {
                    Ok(()) => host.password_saved = true,
                    Err(err) => {
                        e.error = Some(format!("{} : {err}", t.keychain_failed));
                        cx.notify();
                        return;
                    }
                }
            }
        }
        let (id, group) = (host.id, e.group);
        match self.config.ssh.iter_mut().find(|h| h.id == id) {
            Some(existing) => *existing = host,
            None => self.config.ssh.push(host),
        }
        // Moved only if its group changed, so it keeps its place otherwise.
        let current = self.config.groups.iter().find(|g| g.items.contains(&id)).map(|g| g.id);
        let placed = current.is_some() || self.config.ungrouped.contains(&id);
        if !placed || current != group {
            self.config.unplace(id);
            match group.and_then(|g| self.config.groups.iter_mut().find(|x| x.id == g)) {
                Some(g) => g.items.push(id),
                None => self.config.ungrouped.push(id),
            }
        }
        self.close_editor(window, cx);
    }

    fn pick_key(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| {
                if let Some(Editor::Host(e)) = &mut this.editor {
                    if !e.keys.contains(&path) {
                        let shown = ssh::display_path(&path);
                        e.custom_key.update(cx, |f, cx| f.set_text(shown, cx));
                    }
                    e.draft.identity_file = Some(path);
                    e.check_key(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The editor open, over the window.
    pub(super) fn editor_box(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editor = self.editor.as_ref()?;
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let (title, body, buttons) = match editor {
            Editor::Profile(e) => self.profile_body(e, &g, t, cx),
            Editor::Host(e) => self.host_body(e, &g, t, cx),
            Editor::Db(e) => self.db_conn_body(e, &g, t, cx),
        };
        Some(
            div()
                .id("editor-veil")
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(gpui::hsla(0., 0., 0., 0.4))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| this.close_editor(window, cx)))
                .child(
                    // The title and the buttons stay; what's between scrolls when the window is short.
                    glass_panel(&g)
                        .id("editor-box")
                        .w(px(580.))
                        .max_h(gpui::relative(0.92))
                        .p(px(22.))
                        .rounded(px(24.))
                        .bg(with_alpha_hsla(g.panel, 0.97))
                        .shadow(vec![BoxShadow { color: gpui::hsla(0., 0., 0., 0.45), offset: point(px(0.), px(24.)), blur_radius: px(60.), spread_radius: px(0.) }])
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(div().flex_none().text_size(px(18.)).font_weight(FontWeight::BOLD).child(title))
                        .child(div().id("editor-body").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(12.)).pr(px(4.)).children(body))
                        .child(div().flex_none().flex().items_center().gap(px(8.)).pt(px(8.)).children(buttons)),
                )
                .into_any_element(),
        )
    }

    fn profile_body(&self, e: &ProfileEditor, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> (String, Vec<AnyElement>, Vec<AnyElement>) {
        let mut body = vec![label(g, &t.host_name.to_uppercase()), boxed(g, &e.name, false, e.error.is_some())];
        if let Some(err) = e.error {
            body.push(div().text_size(px(12.5)).text_color(colors::danger()).child(err).into_any_element());
        }
        body.push(label(g, &t.color.to_uppercase()));
        body.push(self.color_dots(g, e.color, true, cx));
        if !e.cwds.is_empty() {
            body.push(label(g, &t.profile_panes.to_uppercase()));
            for (i, f) in e.cwds.iter().enumerate() {
                body.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(div().w(px(84.)).flex_none().text_size(px(12.5)).text_color(g.muted).child(t.pane_n.replace("{n}", &(i + 1).to_string())))
                        .child(div().flex_1().min_w_0().child(boxed(g, f, true, false)))
                        .into_any_element(),
                );
            }
        }
        body.push(label(g, &t.commands.to_uppercase()));
        for (i, f) in e.commands.iter().enumerate() {
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(boxed(g, f, true, false)))
                    .child(
                        div()
                            .id(("cmd-remove", i))
                            .size(px(26.))
                            .flex_none()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(g.muted)
                            .cursor_pointer()
                            .hover(|s| s.bg(g.hover))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                if let Some(Editor::Profile(e)) = &mut this.editor {
                                    if i < e.commands.len() {
                                        e.commands.remove(i);
                                    }
                                }
                                this.listen_editor(window, cx);
                                cx.notify();
                            }))
                            .child("✕"),
                    )
                    .into_any_element(),
            );
        }
        body.push(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().min_w_0().child(boxed(g, &e.new_command, true, false)))
                .child(pill(g, "cmd-add", t.commands_add, Kind::Plain, true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.add_command(window, cx))))
                .into_any_element(),
        );
        let buttons = vec![
            div().flex_1().into_any_element(),
            pill(g, "pe-cancel", t.cancel, Kind::Plain, true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.close_editor(window, cx))).into_any_element(),
            pill(g, "pe-save", t.save, Kind::Accent, true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.save_profile(window, cx))).into_any_element(),
        ];
        (t.edit_profile.to_owned(), body, buttons)
    }

    /// The tab colors, the one picked ringed; `clear`: "Remove the color" beside them (the profile's),
    /// else clicking the picked one again removes it (the host's, as in egui).
    pub(super) fn color_dots(&self, g: &Glass, current: Option<Color32>, clear: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let set = |this: &mut Shell, color: Option<Color32>| match &mut this.editor {
            Some(Editor::Profile(e)) => e.color = color,
            Some(Editor::Host(e)) => e.draft.color = color,
            Some(Editor::Db(e)) => e.draft.color = color,
            None => {}
        };
        let dots: Vec<AnyElement> = crate::theme::TAB_COLORS
            .iter()
            .enumerate()
            .map(|(k, c)| {
                let c = *c;
                let on = current == Some(c);
                div()
                    .id(("color", k))
                    .size(px(22.))
                    .rounded_full()
                    .border_2()
                    .border_color(if on { g.text } else { gpui::transparent_black() })
                    .p(px(2.))
                    .cursor_pointer()
                    .hover(|s| s.border_color(g.muted))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        set(this, if on && !clear { None } else { Some(c) });
                        cx.notify();
                    }))
                    .child(div().size_full().rounded_full().bg(colors::hsla(c)))
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .children(dots)
            .when(clear && current.is_some(), |d| {
                d.child(pill(g, "color-none", t.remove_color, Kind::Plain, true).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    set(this, None);
                    cx.notify();
                })))
            })
            .into_any_element()
    }

    fn host_body(&self, e: &HostEditor, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> (String, Vec<AnyElement>, Vec<AnyElement>) {
        let mut body: Vec<AnyElement> = Vec::new();
        let auth = e.draft.auth_method();
        body.push(line(g, t.host_address, div().flex().gap(px(8.)).child(div().flex_1().min_w_0().child(boxed(g, &e.host, false, false))).child(div().w(px(80.)).flex_none().child(boxed(g, &e.port, false, false))).into_any_element()));
        body.push(line(g, t.host_name, boxed(g, &e.name, false, false)));
        body.push(line(g, t.user, boxed(g, &e.user, false, false)));
        let name = |a: SshAuth| match a {
            SshAuth::Auto => t.auth_auto,
            SshAuth::Password => t.auth_password,
            SshAuth::Ask => t.auth_ask,
            SshAuth::Interactive => t.auth_interactive,
            SshAuth::Key => t.auth_key,
        };
        let auth_open = e.open_select == Some("auth");
        let methods: Vec<AnyElement> = SshAuth::ALL
            .into_iter()
            .enumerate()
            .map(|(k, a)| {
                select_option(g, ("auth", k), name(a), auth == a, false)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(Editor::Host(e)) = &mut this.editor {
                            e.draft.auth = Some(a);
                            e.error = None;
                            e.open_select = None;
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        let methods = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(select_toggle(g, "auth-select", name(auth).to_owned(), false, auth_open).on_click(cx.listener(|this, _: &ClickEvent, _, cx| toggle_select(this, "auth", cx))))
            .when(auth_open, |d| d.child(select_list(g, methods)));
        let hint = match auth {
            SshAuth::Auto => Some(t.auth_auto_hint),
            SshAuth::Ask => Some(t.auth_ask_hint),
            SshAuth::Interactive => Some(t.auth_interactive_hint),
            SshAuth::Password | SshAuth::Key => None,
        };
        body.push(line(
            g,
            t.auth,
            div().flex().flex_col().gap(px(6.)).child(methods).children(hint.map(|h| note(g.muted, h))).into_any_element(),
        ));

        if auth == SshAuth::Key {
            let custom = e.draft.identity_file.as_ref().is_some_and(|k| !e.keys.contains(k));
            let key_open = e.open_select == Some("key");
            let mut keys: Vec<AnyElement> = e
                .keys
                .iter()
                .enumerate()
                .map(|(k, key)| {
                    let key = key.clone();
                    let on = e.draft.identity_file.as_ref() == Some(&key);
                    select_option(g, ("key", k), &ssh::display_path(&key), on, true)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(Editor::Host(e)) = &mut this.editor {
                                e.draft.identity_file = Some(key.clone());
                                e.open_select = None;
                                e.check_key(cx);
                            }
                            cx.notify();
                        }))
                        .into_any_element()
                })
                .collect();
            keys.push(
                select_option(g, "key-other", t.key_other, custom, false)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        if let Some(Editor::Host(e)) = &mut this.editor {
                            let typed = e.custom_key.read(cx).text().trim().to_owned();
                            e.draft.identity_file = Some(PathBuf::from(typed));
                            e.open_select = None;
                            e.check_key(cx);
                            window.focus(&e.custom_key.read(cx).focus.clone());
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            let current = match &e.draft.identity_file {
                // A file of its own: its name (its path in the field below).
                Some(k) if custom => k.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| t.key_other.to_owned()),
                Some(k) => ssh::display_path(k),
                None => t.key_none.to_owned(),
            };
            // A file's name in the paths' letters, the menu's words in the others.
            let file = current != t.key_other && current != t.key_none;
            let picker = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().min_w_0().child(select_toggle(g, "key-select", current, file, key_open).on_click(cx.listener(|this, _: &ClickEvent, _, cx| toggle_select(this, "key", cx)))))
                .child(pill(g, "key-browse", t.key_browse, Kind::Plain, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.pick_key(cx))));
            let mut column = div().flex().flex_col().gap(px(6.)).child(picker).when(key_open, |d| d.child(select_list(g, keys)));
            if custom {
                column = column.child(boxed(g, &e.custom_key, true, false));
            }
            match &e.putty {
                Some((_, PuttyKey::Ready { protected })) => column = column.child(note(g.muted, if *protected { t.putty_key_protected } else { t.putty_key })),
                Some((_, PuttyKey::Locked { wrong })) => {
                    column = column.child(note(gpui::yellow(), t.putty_key_locked)).child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w_0().child(boxed(g, &e.putty_pass, false, false)))
                            .child(pill(g, "putty-convert", t.putty_convert, Kind::Plain, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.convert_key(cx)))),
                    );
                    if *wrong {
                        column = column.child(note(colors::danger(), t.putty_wrong_passphrase));
                    }
                }
                Some((_, PuttyKey::Failed(err))) => {
                    let text = err.replace("{unsupported}", t.putty_unsupported).replace("{damaged}", t.putty_damaged).replace("{write}", t.putty_write_failed);
                    column = column.child(div().text_size(px(12.)).text_color(colors::danger()).child(text));
                }
                _ => {}
            }
            body.push(line(g, t.key, column.into_any_element()));
        }

        // Required for the "saved password" method; optional with a key (servers asking for both).
        let password_mode = auth == SshAuth::Password;
        if password_mode || auth == SshAuth::Key {
            let toggle = if e.reveal { t.hide_password } else { t.show_password };
            let mut column = div().flex().flex_col().gap(px(6.)).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(boxed(g, &e.password, false, false)))
                    .child(pill(g, "pw-reveal", toggle, Kind::Plain, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(Editor::Host(e)) = &mut this.editor {
                            e.reveal = !e.reveal;
                            let reveal = e.reveal;
                            // The saved password shown, to check or correct it.
                            if reveal && e.draft.password_saved && !e.password_changed && e.password.read(cx).text().is_empty() {
                                let saved = ssh::load_password(e.draft.id).unwrap_or_default();
                                e.password.update(cx, |f, cx| f.set_text(saved, cx));
                            }
                            e.password.update(cx, |f, cx| f.set_secret(!reveal, cx));
                        }
                        cx.notify();
                    }))),
            );
            if !password_mode && !(e.draft.password_saved && !e.password_changed) {
                column = column.child(note(g.muted, t.optional));
            }
            if e.draft.password_saved && !e.password_changed && !password_mode {
                column = column.child(
                    div().flex().items_center().gap(px(8.)).child(note(g.muted, t.password_saved)).child(pill(g, "pw-forget", t.forget_password, Kind::Plain, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(Editor::Host(e)) = &mut this.editor {
                            e.password.update(cx, |f, cx| f.set_text("", cx));
                            e.password_changed = true;
                        }
                        cx.notify();
                    }))),
                );
            }
            body.push(line(g, if password_mode { t.password } else { t.key_password }, column.into_any_element()));
        }

        body.push(line(g, t.jump, boxed(g, &e.jump, false, false)));
        body.push(line(g, t.start_dir, boxed(g, &e.start_dir, true, false)));
        let colors_on = e.draft.colors;
        body.push(line(
            g,
            t.host_colors,
            div()
                .id("host-colors")
                .flex()
                .items_start()
                .gap(px(8.))
                .cursor_pointer()
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if let Some(Editor::Host(e)) = &mut this.editor {
                        e.draft.colors = !e.draft.colors;
                    }
                    cx.notify();
                }))
                .child(div().mt(px(1.)).size(px(16.)).flex_none().rounded(px(5.)).border_1().border_color(g.edge).when(colors_on, |d| d.bg(g.accent).text_color(g.on_accent).flex().items_center().justify_center().text_size(px(11.)).child("✓")))
                .child(div().flex_1().min_w_0().text_size(px(12.5)).text_color(g.muted).child(t.host_colors_hint))
                .into_any_element(),
        ));
        let groups: Vec<(Uuid, String)> = self.config.groups.iter().filter(|gr| gr.kind() == GroupKind::Ssh).map(|gr| (gr.id, gr.name.clone())).collect();
        let picked = e.group;
        let mut chips = vec![chip(g, "grp-none", t.no_group, picked.is_none())
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(Editor::Host(e)) = &mut this.editor {
                    e.group = None;
                }
                cx.notify();
            }))
            .into_any_element()];
        chips.extend(groups.into_iter().enumerate().map(|(k, (id, name))| {
            chip(g, ("grp", k), &name, picked == Some(id))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(Editor::Host(e)) = &mut this.editor {
                        e.group = Some(id);
                    }
                    cx.notify();
                }))
                .into_any_element()
        }));
        body.push(line(g, t.host_group, div().flex().flex_wrap().gap(px(6.)).children(chips).into_any_element()));
        body.push(line(g, &capitalized(t.color), self.color_dots(g, e.draft.color, false, cx)));

        // Test the connection with what is typed.
        let mut test = div().flex().items_center().gap(px(10.)).child(pill(g, "host-test", &format!("⚡  {}", t.db_test), Kind::Plain, e.testing.is_none()).when(e.testing.is_none(), |d| d.on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.test_host(window, cx)))));
        test = match (&e.testing, &e.tested) {
            (Some(_), _) => test.child(note(g.muted, t.db_testing)),
            (None, Some(Ok(system))) => {
                let text = if system.is_empty() { t.files_connected.to_owned() } else { t.db_test_ok.replace("{v}", system) };
                test.child(div().text_size(px(12.5)).text_color(colors::success()).child(format!("✓  {text}")))
            }
            (None, Some(Err(err))) => test.child(div().flex_1().min_w_0().text_size(px(12.5)).text_color(colors::danger()).child(format!("✗  {err}"))),
            _ => test,
        };
        body.push(test.into_any_element());
        if let Some(err) = &e.error {
            body.push(div().text_size(px(13.)).text_color(colors::danger()).child(err.clone()).into_any_element());
        }
        let mut buttons = Vec::new();
        if !e.is_new {
            let id = e.draft.id;
            buttons.push(
                pill(g, "host-delete", t.delete, Kind::Danger, true)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.close_editor(window, cx);
                        this.delete_host(id);
                    }))
                    .into_any_element(),
            );
        }
        buttons.push(div().flex_1().into_any_element());
        buttons.push(pill(g, "host-cancel", t.cancel, Kind::Plain, true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.close_editor(window, cx))).into_any_element());
        buttons.push(pill(g, "host-save", t.save, Kind::Accent, true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.save_host(window, cx))).into_any_element());
        (if e.is_new { t.new_host } else { t.edit_host }.to_owned(), body, buttons)
    }
}

pub(super) fn capitalized(s: &str) -> String {
    let lower = s.to_lowercase();
    let mut chars = lower.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

pub(super) fn label(g: &Glass, text: &str) -> AnyElement {
    div().pt(px(4.)).text_size(px(11.5)).font_weight(FontWeight::BOLD).text_color(g.muted).child(text.to_owned()).into_any_element()
}

pub(super) fn note(color: gpui::Hsla, text: &str) -> AnyElement {
    div().text_size(px(12.)).text_color(color).child(text.to_owned()).into_any_element()
}

/// A field of the editor, framed (in monospace: a path, a command).
pub(super) fn boxed(g: &Glass, f: &Entity<Field>, mono: bool, error: bool) -> AnyElement {
    div()
        .px(px(10.))
        .py(px(7.))
        .rounded(px(10.))
        .bg(g.picked)
        .border_1()
        .border_color(if error { colors::danger() } else { g.edge })
        .text_size(px(13.))
        .when(mono, |d| d.font_family(crate::ui::pane::mono_font()).text_size(px(12.5)))
        .child(f.clone())
        .into_any_element()
}

/// A labeled line of the host editor: the label on the left, what's set on the right.
pub(super) fn line(g: &Glass, text: &str, control: AnyElement) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(px(14.))
        .child(div().w(px(120.)).flex_none().pt(px(7.)).text_size(px(13.)).text_color(g.muted).child(text.to_owned()))
        .child(div().flex_1().min_w_0().flex().flex_col().child(control))
        .into_any_element()
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Plain,
    Accent,
    Danger,
}

pub(super) fn pill(g: &Glass, id: impl Into<gpui::ElementId>, text: &str, kind: Kind, enabled: bool) -> gpui::Stateful<gpui::Div> {
    let b = div().id(id).flex_none().px(px(16.)).py(px(7.)).rounded_full().font_weight(FontWeight::SEMIBOLD).text_size(px(13.)).child(text.to_owned()).when(!enabled, |d| d.opacity(0.45)).when(enabled, |d| d.cursor_pointer());
    match kind {
        Kind::Plain => b.bg(g.hover).border_1().border_color(g.edge),
        Kind::Accent => b.bg(g.accent).text_color(g.on_accent),
        Kind::Danger => b.border_1().border_color(colors::danger()).text_color(colors::danger()),
    }
}

/// One choice among several.
pub(super) fn chip(g: &Glass, id: impl Into<gpui::ElementId>, text: &str, on: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(11.))
        .py(px(5.))
        .rounded_full()
        .text_size(px(12.5))
        .cursor_pointer()
        .child(SharedString::from(text.to_owned()))
        .when(on, |d| d.bg(g.accent).text_color(g.on_accent))
        .when(!on, |d| d.bg(g.picked).hover(|s| s.bg(g.hover)))
}

/// A drop-down's own list opened or closed (the other closed).
fn toggle_select(this: &mut Shell, which: &'static str, cx: &mut Context<Shell>) {
    if let Some(Editor::Host(e)) = &mut this.editor {
        e.open_select = if e.open_select == Some(which) { None } else { Some(which) };
    }
    cx.notify();
}

/// A drop-down's button: what is picked, a chevron.
fn select_toggle(g: &Glass, id: &'static str, label: String, mono: bool, open: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(32.))
        .px(px(12.))
        .rounded(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .bg(g.picked)
        .border_1()
        .border_color(if open { g.accent } else { g.edge })
        .hover(|s| s.border_color(g.accent))
        .text_size(px(13.))
        .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().when(mono, |d| d.font_family(crate::ui::pane::mono_font())).child(label))
        .child(crate::ui::icons::icon("chevron-down", 14., if open { g.accent } else { g.muted }))
}

/// A drop-down's choices, under its button.
fn select_list(g: &Glass, options: Vec<AnyElement>) -> gpui::Stateful<gpui::Div> {
    div().id("select-list").max_h(px(220.)).overflow_y_scroll().p(px(4.)).rounded(px(10.)).bg(g.panel).border_1().border_color(g.edge).flex().flex_col().gap(px(1.)).children(options)
}

/// One choice: ticked when picked.
fn select_option(g: &Glass, id: impl Into<gpui::ElementId>, label: &str, on: bool, mono: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(28.))
        .px(px(8.))
        .rounded(px(7.))
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .text_size(px(13.))
        .hover(|s| s.bg(g.hover))
        .when(on, |d| d.bg(g.picked).text_color(g.accent))
        .child(div().w(px(14.)).flex_none().child(if on { "✓" } else { "" }))
        .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().when(mono, |d| d.font_family(crate::ui::pane::mono_font())).child(label.to_owned()))
}
