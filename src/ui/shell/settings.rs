//! The settings, a page over the panes: the navigation on the left (the pages in their groups),
//! the page on the right in cards of rows (a label, what it does, its control).

use std::rc::Rc;

mod music;
pub(super) use music::MusicForm;

use gpui::{AnyElement, ClickEvent, Context, FontWeight, KeyDownEvent, SharedString, Window, div, prelude::*, px};

use super::{Shell, with_alpha_hsla};
use crate::config::{self, Category, Config, Settings, ShortcutAction, ToastPosition, ZoomWheel};
use crate::i18n::{Lang, Strings};
use crate::theme::{CHRISTMAS_THEME, LIVE_THEMES, PRESETS, SPECIAL_THEMES, christmas_season};
use crate::ui::Look;
use crate::ui::colors::{self, Glass};
use crate::ui::textarea::{AreaEvent, TextArea};

/// The Claude button over Teams works on macOS, Windows, and Linux under X11.
fn teams_supported() -> bool {
    cfg!(any(target_os = "macos", windows)) || (cfg!(target_os = "linux") && std::env::var_os("DISPLAY").is_some() && std::env::var("XDG_SESSION_TYPE").map_or(true, |s| s != "wayland"))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Page {
    General,
    Appearance,
    Terminal,
    Shortcuts,
    Claude,
    Music,
    Extensions,
    Backup,
    Config,
    Logs,
    About,
    Changelog,
    Features,
}

impl Page {
    pub(super) const ALL: [Page; 13] = [Page::General, Page::Appearance, Page::Terminal, Page::Shortcuts, Page::Claude, Page::Music, Page::Extensions, Page::Backup, Page::Config, Page::Logs, Page::About, Page::Changelog, Page::Features];

    /// Development: a page named in RONNIE_GPUI_SETTINGS ("claude", "backup"…), opened at launch.
    pub(super) fn from_env() -> Option<Page> {
        if !cfg!(debug_assertions) {
            return None;
        }
        let name = std::env::var("RONNIE_GPUI_SETTINGS").ok()?.to_lowercase();
        Page::ALL.into_iter().find(|p| format!("{p:?}").to_lowercase() == name)
    }

    /// The entry of the navigation a page is under (pages akin share one, their tabs on the page).
    fn entry(self) -> Page {
        match self {
            Page::Logs => Page::Config,
            Page::Changelog | Page::Features => Page::About,
            other => other,
        }
    }
}

pub(super) type Set = Rc<dyn Fn(&mut Settings)>;

/// What went wrong applying a setting (Claude Code's hooks…), told in the notifications.
static SETTING_ERROR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub(super) fn set(f: impl Fn(&mut Settings) + 'static) -> Set {
    Rc::new(f)
}

/// The name of a category of the sidebar, as the egui interface names it.
pub(super) fn category_name(t: &Strings, category: Category) -> &'static str {
    match category {
        Category::Local | Category::Games | Category::Talk | Category::Modules => t.cat_local,
        Category::Files => t.cat_files,
        Category::Ssh => t.srv_title,
        Category::Db => t.db_section,
        Category::Music => t.music_nav,
        Category::Notes => t.notes,
        Category::Dev => t.cat_dev,
        Category::Projects => t.cat_projects,
        Category::Track => t.cat_track,
    }
}

impl Shell {
    pub(super) fn open_settings(&mut self, page: Option<Page>, cx: &mut Context<Self>) {
        self.settings_page = match (self.settings_page, page) {
            (Some(_), None) => None,
            (_, Some(p)) => Some(p),
            (None, None) => Some(Page::General),
        };
        self.shortcut_capture = None;
        // The log read again each time it is shown; the config editor starts from the file.
        if self.settings_page == Some(Page::Logs) {
            self.logs = None;
            self.logs_scrolled = false;
        }
        if self.settings_page != Some(Page::Config) && self.config_editor.as_ref().is_some_and(|e| e.area.read(cx).text() == e.base) {
            self.config_editor = None;
        }
        // The recap's rules, edited in a text area of their own.
        if self.settings_page == Some(Page::Claude) && self.recap_rules.is_none() {
            let t = self.config.settings.language.strings();
            let rules = self.config.settings.recap.rules.clone();
            let area = cx.new(|cx| {
                let mut a = TextArea::new(t.recap_rules_hint, cx);
                a.set_text(rules, cx);
                a.auto_height = Some((3, 10));
                a
            });
            let sub = cx.subscribe(&area, |this, area, ev: &AreaEvent, cx| {
                if let AreaEvent::Changed = ev {
                    this.config.settings.recap.rules = area.read(cx).text().to_owned();
                    cx.notify();
                }
            });
            self.recap_rules = Some((area, sub));
        }
        cx.notify();
    }

    /// The browser's extension: Ronnie's new tab, and Claude in Outlook while the setting is on.
    fn extensions_page(&mut self, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = &self.config.settings;
        let mut outlook = vec![row(g, t.extension_row, Some(t.extension_desc), div())];
        if let Some(dir) = crate::outlook::extension_dir() {
            let shown = dir.to_string_lossy().into_owned();
            let (open, copy) = (dir.clone(), shown.clone());
            outlook.push(row(g, t.outlook_claude_steps_title, Some(t.outlook_claude_steps), div()));
            outlook.push(
                div()
                    .py(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().font_family(crate::ui::pane::mono_font()).text_size(px(12.)).text_color(g.muted).child(shown))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .children(crate::outlook::browsers().into_iter().map(|b| {
                                button(g, SharedString::from(format!("extension-install-{}", b.name)), t.extension_install.replace("{}", b.name), move |_, _, _| crate::outlook::open_install(b, crate::outlook::extension_dir()))
                            }))
                            .child(button(g, "outlook-open", t.outlook_claude_open.to_owned(), move |_, _, _| crate::config::open_folder(&open)))
                            .child(button(g, "outlook-copy", t.outlook_claude_copy.to_owned(), move |_, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy.clone())))),
                    )
                    .when_some(crate::outlook::last_error(), |d, e| d.child(div().text_size(px(12.5)).text_color(crate::ui::colors::danger()).child(e)))
                    .into_any_element(),
            );
        }
        // Chrome's theme: an extension of its own.
        outlook.push(row(g, t.chrome_theme_row, Some(t.chrome_theme_desc), div()));
        if let Some(dir) = crate::outlook::theme_dir() {
            outlook.push(
                div()
                    .pb(px(10.))
                    .flex()
                    .gap(px(8.))
                    .children(crate::outlook::browsers().into_iter().map(|b| {
                        let dir = dir.clone();
                        button(g, SharedString::from(format!("theme-install-{}", b.name)), t.chrome_theme_install.replace("{}", b.name), move |_, _, _| crate::outlook::open_install(b, Some(dir.clone())))
                    }))
                    .into_any_element(),
            );
        }
        outlook.push(row(g, t.outlook_claude_row, Some(t.outlook_claude_desc), toggle(g, "outlook", s.outlook_claude, set(|s| s.outlook_claude = !s.outlook_claude), cx)));
        outlook.extend(self.account_row(g, t, "outlook-account", cx));
        vec![card(g, Some(t.outlook_claude_section), outlook)]
    }

    /// The account Claude answers with in Outlook, Teams, the recap and the notes: nothing to choose with
    /// only one on this computer.
    fn account_row(&self, g: &Glass, t: &'static Strings, id: &'static str, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !crate::claude::several_accounts() {
            return None;
        }
        let names: Vec<String> = crate::claude::local_roots().iter().map(|r| super::assistant::label(r.as_ref())).collect();
        // One gone since: the account Ronnie runs with, the first, answers.
        let picked = names.iter().position(|n| *n == self.config.settings.claude_account).unwrap_or(0);
        let options = names.into_iter().enumerate().map(|(k, name)| {
            let account = if k == 0 { String::new() } else { name.clone() };
            (name, k == picked, set(move |s| s.claude_account = account.clone()))
        });
        Some(row(g, t.claude_account_row, Some(t.claude_account_desc), choice(g, id, options, cx)))
    }

    fn claude_page(&mut self, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = &self.config.settings;
        // Read each time: Claude Code's settings may change elsewhere.
        let connected = crate::claude::connected();
        let hooks = |f: fn(&mut Settings)| {
            set(move |s: &mut Settings| {
                let before = s.clone();
                f(s);
                if let Err(e) = crate::claude::set_hooks(s.claude_notify, s.claude_context, s.claude_worklog) {
                    *s = before;
                    *SETTING_ERROR.lock().unwrap_or_else(|p| p.into_inner()) = Some(e);
                }
            })
        };
        let usage = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .when(connected, |d| d.child(div().text_size(px(12.5)).text_color(crate::ui::colors::success()).child(format!("✓  {}", t.claude_connected_label))))
            .child(button(
                g,
                "claude-connect",
                if connected { t.claude_disconnect } else { t.claude_connect }.to_owned(),
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    let done = if connected { crate::claude::disconnect() } else { crate::claude::connect() };
                    match done {
                        Ok(()) => this.config.settings.claude_statusline = !connected,
                        Err(e) => this.errors.push(e),
                    }
                    cx.notify();
                }),
            ));
        let mut rows = vec![
            row(g, t.claude_usage_row, Some(t.claude_usage_desc), usage),
            row(g, t.claude_show_row, Some(t.claude_show_desc), toggle(g, "claude-usage", s.claude_usage, set(|s| s.claude_usage = !s.claude_usage), cx)),
            row(g, t.claude_notify_row, Some(t.claude_notify_desc), toggle(g, "claude-notify", s.claude_notify, hooks(|s| s.claude_notify = !s.claude_notify), cx)),
            row(g, t.claude_context_row, Some(t.claude_context_desc), toggle(g, "claude-context", s.claude_context, hooks(|s| s.claude_context = !s.claude_context), cx)),
            row(
                g,
                t.claude_worklog_row,
                Some(t.claude_worklog_desc),
                toggle(
                    g,
                    "claude-worklog",
                    s.claude_worklog,
                    hooks(|s| {
                        s.claude_worklog = !s.claude_worklog;
                        s.claude_worklog_asked = true;
                    }),
                    cx,
                ),
            ),
        ];
        if teams_supported() {
            let note = if cfg!(target_os = "macos") { t.teams_claude_mac } else if cfg!(windows) { t.teams_claude_windows } else { t.teams_claude_linux };
            let desc = format!("{} {note}", t.teams_claude_desc);
            rows.push(row(g, t.teams_claude_row, Some(&desc), toggle(g, "teams", s.teams_claude, set(|s| s.teams_claude = !s.teams_claude), cx)));
        }
        rows.extend(self.account_row(g, t, "claude-account", cx));
        let mut recap = vec![row(g, t.recap_row, Some(t.recap_desc), toggle(g, "recap", s.recap.on, set(|s| s.recap.on = !s.recap.on), cx))];
        if s.recap.on {
            recap.push(row(g, t.recap_hour, Some(t.recap_hour_desc), stepper(g, "recap-hour", format!("{} h", s.recap.hour), set(|s| s.recap.hour = (s.recap.hour + 23) % 24), set(|s| s.recap.hour = (s.recap.hour + 1) % 24), cx)));
            recap.push(row(g, t.recap_now, Some(t.recap_now_desc), button(g, "recap-now", t.recap_now.to_owned(), |_, _, cx| {
                cx.global_mut::<crate::ui::Shared>().recap.write_now();
                cx.refresh_windows();
            })));
            recap.push(row(g, t.recap_rules, Some(t.recap_rules_desc), div()));
            if let Some((area, _)) = &self.recap_rules {
                recap.push(div().pb(px(12.)).child(div().p(px(10.)).rounded(px(12.)).bg(g.picked).border_1().border_color(g.edge).child(area.clone())).into_any_element());
            }
        }
        vec![card(g, None, rows), card(g, Some(t.recap_section), recap)]
    }

    /// A setting changed: what depends on it follows (the look, the terminals' text…).
    pub(super) fn change(&mut self, f: &Set, cx: &mut Context<Self>) {
        let before = self.config.settings.clone();
        f(&mut self.config.settings);
        if let Some(e) = SETTING_ERROR.lock().unwrap_or_else(|p| p.into_inner()).take() {
            self.errors.push(e);
        }
        let after = self.config.settings.clone();
        // The menu bar in the new language.
        #[cfg(target_os = "macos")]
        if before.language != after.language {
            super::super::menubar::install(cx, after.language.strings());
        }
        if before.restore_scrollback && !after.restore_scrollback {
            crate::shell::forget_scrollbacks();
        }
        if before.scrollback != after.scrollback {
            self.set_scrollback(after.scrollback, cx);
        }
        let fonts = before.ui_font != after.ui_font || before.mono_font != after.mono_font;
        if fonts {
            crate::ui::set_fonts(&after);
        }
        if fonts || before.theme != after.theme || before.christmas_motion != after.christmas_motion || before.font_size != after.font_size || before.wallpaper != after.wallpaper || before.shortcuts != after.shortcuts || before.clipboard_from_programs != after.clipboard_from_programs {
            let theme = crate::theme::Preset::find(&after.theme).theme();
            cx.set_global(Look::new(theme, &self.config));
            cx.refresh_windows();
        }
        cx.notify();
    }

    /// Recording a shortcut: the next key with a modifier becomes it; Escape cancels.
    pub(super) fn capture_shortcut(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(action) = self.shortcut_capture else { return false };
        let k = &ev.keystroke;
        let m = &k.modifiers;
        if k.key == "escape" {
            self.shortcut_capture = None;
        } else if (m.platform || m.control || m.alt)
            && let Some(shortcut) = crate::ui::keys::typed(k)
        {
            *action.get_mut(&mut self.config.settings.shortcuts) = shortcut;
            self.shortcut_capture = None;
        }
        cx.notify();
        true
    }

    pub(super) fn settings_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let page = self.settings_page.unwrap_or(Page::General);
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let _ = window;

        // The navigation.
        let groups: [&[(Page, &str, &str)]; 4] = [
            &[(Page::General, "settings", t.general), (Page::Appearance, "contrast", t.appearance), (Page::Terminal, "terminal", t.set_terminal), (Page::Shortcuts, "keyboard", t.shortcuts)],
            &[(Page::Claude, "asterisk", t.set_claude)],
            &[(Page::Music, "music", t.music_nav), (Page::Extensions, "plug", t.extensions_nav)],
            &[(Page::Backup, "save", t.backup_section), (Page::Config, "code", t.nav_advanced)],
        ];
        let mut nav = div().w(px(220.)).flex_none().flex().flex_col().gap(px(2.)).p(px(16.)).child(div().text_size(px(20.)).font_weight(FontWeight::EXTRA_BOLD).pb(px(16.)).px(px(8.)).child(t.settings));
        for (k, (pages, name)) in groups.into_iter().zip(t.settings_groups.split('|')).enumerate() {
            nav = nav.child(div().pt(px(if k > 0 { 14. } else { 0. })).pb(px(4.)).px(px(10.)).text_size(px(10.5)).font_weight(FontWeight::BOLD).text_color(g.muted).child(name.to_uppercase()));
            for &(p, icon, label) in pages {
                nav = nav.child(nav_item(&g, p, icon, label, page.entry() == p, cx));
            }
        }
        nav = nav.child(div().flex_1()).child(nav_item(&g, Page::About, "info", t.about, page.entry() == Page::About, cx));

        let (title, subtitle) = match page {
            Page::General => (t.general, t.sub_general),
            Page::Appearance => (t.appearance, t.sub_appearance),
            Page::Terminal => (t.set_terminal, t.sub_terminal),
            Page::Shortcuts => (t.shortcuts, t.sub_shortcuts),
            Page::Claude => (t.set_claude, t.sub_claude),
            Page::Music => (t.music_nav, t.sub_music),
            Page::Extensions => (t.extensions_nav, t.sub_extensions),
            Page::Backup => (t.backup_section, t.sub_backup),
            Page::Config => (t.config_file, t.sub_config),
            Page::Logs => (t.logs_nav, t.sub_logs),
            Page::About => (t.about, t.sub_about),
            Page::Changelog => (t.changelog_nav, t.sub_changelog),
            Page::Features => (t.features_nav, t.sub_features),
        };
        let tabs: &[(Page, &str)] = match page.entry() {
            Page::Config => &[(Page::Config, t.config_nav), (Page::Logs, t.logs_nav)],
            Page::About => &[(Page::About, t.about), (Page::Changelog, t.changelog_nav), (Page::Features, t.features_nav)],
            _ => &[],
        };
        let body: Vec<AnyElement> = match page {
            Page::General => self.general_page(&g, t, cx),
            Page::Appearance => self.appearance_page(&g, t, cx),
            Page::Terminal => self.terminal_page(&g, t, cx),
            Page::Shortcuts => self.shortcuts_page(&g, t, cx),
            Page::Claude => self.claude_page(&g, t, cx),
            Page::About => self.about_page(&g, t, cx),
            Page::Logs => self.logs_page(&g, t, cx),
            Page::Music => self.music_page(&g, t, cx),
            Page::Extensions => self.extensions_page(&g, t, cx),
            Page::Backup => self.backup_page(&g, t, cx),
            Page::Changelog => changelog_page(&g, t),
            Page::Features => features_page(&g, t),
            Page::Config => self.config_page(&g, t, cx),
        };
        let head = div()
            .flex()
            .items_start()
            .child(div().flex_1().flex().flex_col().gap(px(4.)).child(div().text_size(px(24.)).font_weight(FontWeight::EXTRA_BOLD).child(title)).child(div().text_size(px(13.)).text_color(g.muted).child(subtitle)))
            .child(
                div()
                    .id("settings-close")
                    .size(px(32.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(g.muted)
                    .cursor_pointer()
                    .hover(|s| s.bg(g.hover).text_color(g.text))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.settings_page = None;
                        this.shortcut_capture = None;
                        this.focus_pane(window, cx);
                        cx.notify();
                    }))
                    .child("✕"),
            );
        let mut content = div().flex_1().min_w_0().flex().flex_col().gap(px(16.)).p(px(24.)).child(head);
        if !tabs.is_empty() {
            content = content.child(div().flex().gap(px(6.)).children(tabs.iter().map(|&(p, label)| {
                let on = p == page;
                div()
                    .id(SharedString::from(format!("stab-{p:?}")))
                    .px(px(14.))
                    .py(px(6.))
                    .rounded_full()
                    .text_size(px(13.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(g.accent).text_color(g.on_accent))
                    .when(!on, |d| d.bg(g.hover).hover(|s| s.bg(g.picked)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_settings(Some(p), cx)))
                    .child(label)
            })));
        }
        content = content.child(div().id("settings-body").flex_1().min_h_0().overflow_y_scroll().pr(px(8.)).flex().flex_col().gap(px(16.)).children(body));
        div()
            .size_full()
            .flex()
            .rounded(px(22.))
            .overflow_hidden()
            .bg(g.pane)
            .border_1()
            .border_color(g.edge)
            // Rounded as the panel: GPUI clips a child to its parent's box, not to its rounded corners.
            .child(div().h_full().rounded_l(px(21.)).bg(with_alpha_hsla(g.panel, 0.6)).border_r_1().border_color(g.edge).child(nav))
            .child(content)
            .into_any_element()
    }

    fn general_page(&self, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = &self.config.settings;
        let langs = Lang::ALL.iter().rev().map(|l| {
            let l = *l;
            (l.label().to_owned(), s.language == l, set(move |s| s.language = l))
        });
        let styles = [(config::NotifyStyle::Both, t.notify_both), (config::NotifyStyle::System, t.notify_system), (config::NotifyStyle::InApp, t.notify_in_app)].map(|(v, label)| (label.to_owned(), s.notify_style == v, set(move |s| s.notify_style = v)));
        let positions = ToastPosition::ALL.map(|p| (position_name(p).to_owned(), s.toast_position == p, set(move |s| s.toast_position = p)));
        let mut notifications = vec![
            row(g, t.notify_commands, Some(t.notify_commands_hint), toggle(g, "notify", s.notify_commands, set(|s| s.notify_commands = !s.notify_commands), cx)),
            row(g, t.notify_after, Some(t.notify_after_desc), stepper(g, "notify-after", format!("{} s", s.notify_after), set(|s| s.notify_after = step_secs(s.notify_after, false)), set(|s| s.notify_after = step_secs(s.notify_after, true)), cx)),
            row(g, t.notify_style, Some(t.notify_style_desc), choice(g, "notify-style", styles, cx)),
        ];
        if s.notify_style.in_app() {
            notifications.push(row(g, t.toast_position, Some(t.toast_position_desc), choice(g, "toast", positions, cx)));
        }
        vec![
            card(g, None, vec![row(g, t.language, Some(t.language_desc), choice(g, "lang", langs, cx))]),
            card(
                g,
                Some(t.set_startup),
                vec![
                    row(g, t.splash_setting, Some(t.splash_setting_desc), toggle(g, "splash", s.splash, set(|s| s.splash = !s.splash), cx)),
                    row(g, t.tour_setting, Some(t.tour_setting_desc), button(g, "tour-replay", t.tour_replay.to_owned(), cx.listener(|this, _: &ClickEvent, window, cx| this.start_tour(window, cx)))),
                ],
            ),
            card(g, Some(t.set_notifications), notifications),
            #[cfg(target_os = "macos")]
            self.knock_card(g, t, cx),
            card(
                g,
                Some(t.set_guards),
                vec![
                    row(g, t.metal_guard, Some(t.metal_guard_desc), toggle(g, "guard", s.metal_guard, set(|s| s.metal_guard = !s.metal_guard), cx)),
                    row(g, t.confirm_close_busy, Some(t.confirm_close_busy_desc), toggle(g, "close-busy", s.confirm_close_busy, set(|s| s.confirm_close_busy = !s.confirm_close_busy), cx)),
                    row(g, t.db_confirm_changes, Some(t.db_confirm_changes_desc), toggle(g, "db-confirm", s.db_confirm_changes, set(|s| s.db_confirm_changes = !s.db_confirm_changes), cx)),
                ],
            ),
        ]
    }

    /// Knocks on the MacBook bring Ronnie forward (see knock.rs): the setting (the service installed with
    /// the administrator's password), the sequence recorded, how near and how hard.
    #[cfg(target_os = "macos")]
    fn knock_card(&self, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> AnyElement {
        use crate::knock;
        if !knock::available() {
            return div().into_any_element();
        }
        let k = &self.config.settings.knock;
        let busy = knock::busy();
        let on = k.on;
        let switch = toggle(g, "knock", on, set(|_| {}), cx);
        let switch = div().id("knock-switch").child(switch).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            cx.stop_propagation();
            this.knock_install(!on, cx);
        }));
        let mut rows = vec![row(g, t.knock_row, Some(t.knock_desc), switch)];
        let error = knock::last_error().filter(|e| e != "cancelled");
        if busy {
            rows.push(row(g, t.knock_waiting, None, div()));
        } else if on && !knock::installed() {
            rows.push(row(g, t.knock_missing, error.as_deref(), button(g, "knock-install", t.knock_install.to_owned(), cx.listener(|this, _: &ClickEvent, _, cx| this.knock_install(true, cx)))));
        } else if on {
            // The sequence: dots spaced as its taps.
            let dots = |gaps: &[u32], count: usize| {
                let dot = || div().size(px(10.)).rounded_full().bg(g.accent).flex_none();
                let mut d = div().flex().items_center().child(dot());
                for i in 1..count {
                    let w = gaps.get(i - 1).map_or(14., |&ms| (ms as f32 / 8.).clamp(6., 120.));
                    d = d.child(div().w(px(w)).flex_none()).child(dot());
                }
                d
            };
            let pattern = if let Some(rec) = &self.knock_rec {
                let (title, hint) = match rec.step {
                    knock::Step::First | knock::Step::Done(_) => (t.knock_first, t.knock_first_hint),
                    knock::Step::Again => (t.knock_again, t.knock_first_hint),
                    knock::Step::Mismatch => (t.knock_mismatch, t.knock_first_hint),
                };
                let n = rec.count();
                div()
                    .py(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(div().flex_1().flex().flex_col().gap(px(6.)).child(div().text_size(px(14.)).child(title)).child(div().text_size(px(12.5)).text_color(g.muted).child(hint)).when(n > 0, |d| d.child(dots(&[], n))))
                    .child(button(g, "knock-cancel", t.knock_cancel.to_owned(), cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.knock_rec = None;
                        cx.notify();
                    })))
                    .into_any_element()
            } else {
                let label = if k.pattern.is_empty() { t.knock_record } else { t.knock_change };
                let record = button(g, "knock-record", label.to_owned(), cx.listener(|this, _: &ClickEvent, _, cx| this.knock_record(cx)));
                div()
                    .py(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(div().text_size(px(14.)).child(t.knock_pattern))
                            .child(if k.pattern.is_empty() { div().text_size(px(12.5)).text_color(g.muted).child(t.knock_pattern_none) } else { dots(&k.pattern, k.pattern.len() + 1) })
                            .when_some(error.clone(), |d, e| d.child(div().text_size(px(12.5)).text_color(colors::danger()).child(e))),
                    )
                    .child(record)
                    .into_any_element()
            };
            rows.push(pattern);
            let levels = [t.knock_strict, t.knock_normal, t.knock_loose].into_iter().enumerate().map(|(i, label)| {
                let i = i as u8;
                (label.to_owned(), k.tolerance == i, set(move |s| s.knock.tolerance = i))
            });
            rows.push(row(g, t.knock_tolerance, Some(t.knock_tolerance_desc), choice(g, "knock-tolerance", levels, cx)));
            rows.push(row(
                g,
                t.knock_sensitivity,
                Some(t.knock_sensitivity_desc),
                stepper(g, "knock-sensitivity", format!("{} / 5", k.sensitivity), set(|s| s.knock.sensitivity = s.knock.sensitivity.saturating_sub(1).max(1)), set(|s| s.knock.sensitivity = (s.knock.sensitivity + 1).min(5)), cx),
            ));
        } else if let Some(e) = error {
            rows.push(row(g, t.knock_missing, Some(&e), div()));
        }
        card(g, Some(t.knock_section), rows)
    }

    /// The knock service installed or taken away (macOS asks for the password), the setting following.
    #[cfg(target_os = "macos")]
    fn knock_install(&mut self, on: bool, cx: &mut Context<Self>) {
        if crate::knock::busy() {
            return;
        }
        let t = self.config.settings.language.strings();
        let prompt = if on { t.knock_prompt_on } else { t.knock_prompt_off };
        self.knock_rec = None;
        crate::knock::set_installed(on, prompt.to_owned(), || {});
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
                if crate::knock::busy() {
                    continue;
                }
                let ok = crate::knock::last_error().is_none();
                let _ = this.update(cx, |this, cx| {
                    // Turned on: only once installed; off: once taken away, or anyway if nothing was there.
                    let now = if ok { on } else { !on && crate::knock::installed() };
                    if this.config.settings.knock.on != now || ok {
                        this.change(&set(move |s| s.knock.on = now), cx);
                    }
                    cx.notify();
                });
                break;
            }
        })
        .detach();
        cx.notify();
    }

    /// A sequence recorded: tapped twice alike through the service, then kept.
    #[cfg(target_os = "macos")]
    fn knock_record(&mut self, cx: &mut Context<Self>) {
        let tolerance = crate::knock::tolerance(self.config.settings.knock.tolerance);
        match crate::knock::Recording::start(tolerance) {
            Ok(rec) => self.knock_rec = Some(rec),
            Err(e) => {
                let t = self.config.settings.language.strings();
                self.errors.push(format!("{} ({e})", t.knock_no_service));
                return;
            }
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(60)).await;
                let going = this.update(cx, |this, cx| {
                    let Some(rec) = &mut this.knock_rec else { return false };
                    rec.tick();
                    if let crate::knock::Step::Done(pattern) = rec.step.clone() {
                        this.knock_rec = None;
                        this.change(&set(move |s| s.knock.pattern = pattern.clone()), cx);
                    }
                    cx.notify();
                    this.knock_rec.is_some()
                });
                if !matches!(going, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn appearance_page(&self, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = &self.config.settings;
        let christmas_worn = s.theme == CHRISTMAS_THEME;
        let in_season = christmas_season(chrono::Local::now().date_naive());
        let wallpapers = colors::WALLPAPERS.iter().zip(t.wallpaper_names.split('|')).map(|(id, name)| {
            let id = *id;
            (name.to_owned(), s.wallpaper == id, set(move |s| s.wallpaper = id.to_owned()))
        });
        // The fonts: the one in use lit (the interface's first is the system's).
        let ui_now = crate::ui::ui_font();
        let ui_fonts = crate::ui::UI_FONTS.iter().enumerate().map(|(k, f)| {
            let f = *f;
            (f, if k == 0 { t.font_system } else { f }, ui_now == f, set(move |s| s.ui_font = if k == 0 { String::new() } else { f.to_owned() }))
        });
        let mono_now = crate::ui::mono_font();
        let mono_fonts = crate::ui::MONO_FONTS.iter().map(|f| {
            let f = *f;
            (f, f, mono_now == f, set(move |s| s.mono_font = f.to_owned()))
        });
        let mut categories = vec![row(g, t.resources_setting, Some(t.resources_setting_desc_glass), toggle(g, "resources", s.resources_panel, set(|s| s.resources_panel = !s.resources_panel), cx))];
        // The terminals always stay (no switch); the others leave the dock or the island.
        for category in Category::ordered(&s.category_order).into_iter().filter(|c| *c != Category::Local) {
            let on = !s.hidden_categories.contains(&category);
            let desc = None;
            categories.push(row(
                g,
                category_name(t, category),
                desc,
                toggle(
                    g,
                    SharedString::from(format!("cat-{category:?}")),
                    on,
                    set(move |s| {
                        if s.hidden_categories.contains(&category) {
                            s.hidden_categories.retain(|c| *c != category);
                        } else {
                            s.hidden_categories.push(category);
                        }
                    }),
                    cx,
                ),
            ));
        }
        let mut out = vec![
            card(
                g,
                Some(t.set_interface),
                vec![
                    // The Christmas theme brings its own, Obsidienne too: none to pick while it's worn.
                    if christmas_worn || g.obsidian {
                        row(g, t.wallpaper_setting, Some(t.wallpaper_setting_desc), div().text_size(px(12.5)).text_color(g.muted).child(t.wallpaper_by_theme).into_any_element())
                    } else {
                        row(g, t.wallpaper_setting, Some(t.wallpaper_setting_desc), choice(g, "wallpaper", wallpapers, cx))
                    },
                    row(
                        g,
                        t.font_size,
                        Some(t.font_size_desc),
                        stepper(g, "font-size", format!("{} pt", s.font_size), set(|s| s.font_size = (s.font_size - 1.0).max(*config::FONT_SIZES.start())), set(|s| s.font_size = (s.font_size + 1.0).min(*config::FONT_SIZES.end())), cx),
                    ),
                    font_row(g, "ui-font", t.font_ui, t.font_ui_desc, (t.font_ui_sample, None), ui_fonts, cx),
                    font_row(g, "mono-font", t.font_mono, t.font_mono_desc, ("if x != 0 { l1 => O0 }", Some(t.font_mono_sample)), mono_fonts, cx),
                    // (No arrows of the profiles' bar: there is no such bar, the island lists the profiles.)
                ],
            ),
            card(g, Some(t.sidebar_setting_glass), categories),
        ];
        // Christmas, in its season (or while still worn): put on or taken off at will.
        if in_season || christmas_worn {
            out.push(div().pt(px(6.)).text_size(px(15.)).font_weight(FontWeight::BOLD).child(t.themes_season).into_any_element());
            out.push(self.christmas_card(g, christmas_worn, cx));
            out.push(card(g, None, vec![row(g, t.christmas_motion, Some(t.christmas_motion_desc), toggle(g, "christmas-motion", s.christmas_motion, set(|s| s.christmas_motion = !s.christmas_motion), cx))]));
        }
        // The universes (special themes whose touches the GPUI interface draws), then the usual themes
        // by light (the other special ones come back later, with their touches).
        for (pick, title) in [(None, t.themes_universe), (Some(true), t.themes_dark), (Some(false), t.themes_light)] {
            out.push(div().pt(px(6.)).text_size(px(15.)).font_weight(FontWeight::BOLD).child(title).into_any_element());
            let shown = move |p: &&crate::theme::Preset| match pick {
                None => LIVE_THEMES.contains(&p.id),
                Some(dark) => p.dark == dark && !SPECIAL_THEMES.contains(&p.id) && !LIVE_THEMES.contains(&p.id),
            };
            let cards = PRESETS.iter().filter(shown).map(|p| {
                let theme = p.theme();
                let on = s.theme == p.id;
                let id = p.id;
                let swatch = |c: ecolor::Color32| div().size(px(14.)).rounded_full().bg(colors::hsla(c));
                div()
                    .id(SharedString::from(format!("theme-{id}")))
                    .w(px(150.))
                    .rounded(px(16.))
                    .overflow_hidden()
                    .border_2()
                    .border_color(if on { g.accent } else { g.edge })
                    .cursor_pointer()
                    .hover(|s| s.border_color(g.muted))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.change(&set(move |s| s.theme = id.to_owned()), cx)))
                    .child(
                        div()
                            .h(px(64.))
                            .bg(colors::hsla(theme.bg))
                            .relative()
                            // A live theme: its painting, behind the sample.
                            .when_some(super::live::Kind::of(&theme), |d, kind| d.child(gpui::img(kind.scene()).absolute().top_0().left_0().size_full().object_fit(gpui::ObjectFit::Cover)))
                            .p(px(10.))
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(div().font_family(crate::ui::pane::mono_font()).text_size(px(11.)).text_color(colors::hsla(theme.fg)).child("❯ ronnie"))
                            .child(div().flex().gap(px(4.)).child(swatch(theme.accent)).child(swatch(theme.ansi[1])).child(swatch(theme.ansi[2])).child(swatch(theme.ansi[3])).child(swatch(theme.ansi[4]))),
                    )
                    .child(
                        div()
                            .px(px(10.))
                            .py(px(7.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .bg(g.hover)
                            .child(p.name)
                            // A theme with depth says so.
                            .when(theme.obsidian && !p.name.ends_with("3D"), |d| d.child(div().px(px(6.)).rounded(px(5.)).bg(colors::hsla(theme.accent)).text_color(colors::hsla(theme.bg)).text_size(px(10.)).line_height(px(16.)).font_weight(FontWeight::BOLD).child("3D"))),
                    )
            });
            out.push(div().flex().flex_wrap().gap(px(12.)).children(cards).into_any_element());
        }
        out
    }

    /// The Christmas theme's card: wider than the others, a winter night in small (snow, a string of
    /// lights, the fir trees). Put on, it keeps the theme worn before for the end of the season.
    fn christmas_card(&self, g: &Glass, on: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = crate::theme::Preset::find(CHRISTMAS_THEME).theme();
        let night = colors::hsla(theme.bg);
        let mut scene = div().relative().h(px(96.)).overflow_hidden().bg(night).p(px(12.)).flex().flex_col().gap(px(6.));
        // A glow of the northern light and of the fires below.
        scene = scene
            .child(div().absolute().left(px(-30.)).top(px(-40.)).size(px(120.)).rounded_full().bg(colors::hex(0x10b981, 0.10)).shadow(vec![gpui::BoxShadow { color: colors::hex(0x10b981, 0.35), offset: gpui::point(px(0.), px(0.)), blur_radius: px(50.), spread_radius: px(0.) }]))
            .child(div().absolute().right(px(-20.)).bottom(px(-50.)).size(px(110.)).rounded_full().bg(colors::hex(0xe11d48, 0.10)).shadow(vec![gpui::BoxShadow { color: colors::hex(0xe11d48, 0.35), offset: gpui::point(px(0.), px(0.)), blur_radius: px(50.), spread_radius: px(0.) }]));
        // Snow, still.
        for i in 0..26u32 {
            let (x, y) = ((i * 73 % 300) as f32 + 6., (i * 37 % 86) as f32 + 4.);
            let size = if i % 5 == 0 { 3. } else { 1.8 };
            scene = scene.child(div().absolute().left(px(x)).top(px(y)).size(px(size)).rounded_full().bg(colors::hex(0xf4f9ff, if i % 5 == 0 { 0.8 } else { 0.5 })));
        }
        // The lights along the top.
        const BULBS: [u32; 5] = [0xffc95c, 0xff4d6d, 0x4ade80, 0x7dd3fc, 0xfff1d6];
        for i in 0..14u32 {
            let x = 8. + i as f32 * 22.;
            let u = (x / 312.) * 2. - 1.;
            let y = 2. + 6. * (1. - u * u);
            let c = BULBS[i as usize % BULBS.len()];
            scene = scene.child(div().absolute().left(px(x)).top(px(y)).w(px(5.)).h(px(7.)).rounded_full().bg(colors::hex(c, 0.95)).shadow(vec![gpui::BoxShadow { color: colors::hex(c, 0.8), offset: gpui::point(px(0.), px(0.)), blur_radius: px(8.), spread_radius: px(0.) }]));
        }
        scene = scene
            .child(div().pt(px(14.)).font_family(crate::ui::pane::mono_font()).text_size(px(11.)).text_color(colors::hsla(theme.fg)).child("❯ ronnie ho ho ho"))
            .child(div().absolute().right(px(14.)).bottom(px(6.)).text_size(px(26.)).text_color(colors::hex(0x0f2a22, 1.)).child("▲▲"));
        div()
            .id("theme-noel")
            .w(px(312.))
            // Not squeezed by the page's column (hidden overflow lets a flex child shrink to nothing).
            .flex_none()
            .rounded(px(16.))
            .overflow_hidden()
            .border_2()
            .border_color(if on { g.accent } else { g.edge })
            .cursor_pointer()
            .hover(|s| s.border_color(g.muted))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.change(
                    &set(|s| {
                        if s.theme != CHRISTMAS_THEME {
                            s.theme_before_christmas = Some(std::mem::replace(&mut s.theme, CHRISTMAS_THEME.to_owned()));
                        }
                    }),
                    cx,
                )
            }))
            .child(scene)
            .child(div().px(px(10.)).py(px(7.)).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).bg(g.hover).child("Noël ❄"))
            .into_any_element()
    }

    fn terminal_page(&self, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = &self.config.settings;
        vec![
            card(
                g,
                Some(t.set_display),
                vec![
                    row(g, t.show_cwd, Some(t.show_cwd_desc), toggle(g, "show-cwd", s.show_cwd, set(|s| s.show_cwd = !s.show_cwd), cx)),
                    row(g, t.restore_scrollback, Some(t.restore_scrollback_desc), toggle(g, "restore", s.restore_scrollback, set(|s| s.restore_scrollback = !s.restore_scrollback), cx)),
                    row(g, t.scrollback, Some(t.scrollback_desc), stepper(g, "scrollback", s.scrollback.to_string(), set(|s| s.scrollback = step_lines(s.scrollback, false)), set(|s| s.scrollback = step_lines(s.scrollback, true)), cx)),
                ],
            ),
            card(g, Some(t.ssh_tab), vec![row(g, t.health_row, Some(t.health_desc), toggle(g, "health", s.server_health, set(|s| s.server_health = !s.server_health), cx))]),
            card(
                g,
                Some(t.set_typing),
                vec![
                    row(g, t.path_suggestions, Some(t.path_suggestions_desc), toggle(g, "paths", s.path_suggestions, set(|s| s.path_suggestions = !s.path_suggestions), cx)),
                    row(g, t.clipboard_from_programs, Some(t.clipboard_desc), toggle(g, "osc52", s.clipboard_from_programs, set(|s| s.clipboard_from_programs = !s.clipboard_from_programs), cx)),
                ],
            ),
        ]
    }

    fn shortcuts_page(&self, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = &self.config.settings.shortcuts;
        let defaults = config::Shortcuts::default();
        let chords: Vec<Option<config::Chord>> = ShortcutAction::ALL.iter().map(|a| a.get(s).chord()).collect();
        let mut out = Vec::new();
        if (config::Shortcuts { plain_clipboard: defaults.plain_clipboard, ..s.clone() }) != defaults {
            out.push(
                div()
                    .flex()
                    .justify_end()
                    .child(button(g, "reset-all", format!("↺  {}", t.shortcut_reset_all), cx.listener(|this, _: &ClickEvent, _, cx| this.change(&set(|s| s.shortcuts = config::Shortcuts { plain_clipboard: s.shortcuts.plain_clipboard, ..config::Shortcuts::default() }), cx))))
                    .into_any_element(),
            );
        }
        let rows = ShortcutAction::ALL
            .into_iter()
            .enumerate()
            .map(|(i, action)| {
                let current = action.get(s).clone();
                let default = action.get(&defaults).clone();
                let recording = self.shortcut_capture == Some(action);
                let conflict = chords[i].is_some() && chords.iter().enumerate().any(|(j, c)| j != i && *c == chords[i]);
                let text = if recording { t.shortcut_press.to_owned() } else { current.label() };
                let mut control = div().flex().items_center().gap(px(6.)).child(
                    div()
                        .id(SharedString::from(format!("sc-{i}")))
                        .min_w(px(150.))
                        .px(px(12.))
                        .py(px(6.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(if recording { g.accent } else { g.edge })
                        .bg(g.hover)
                        .font_family(crate::ui::pane::mono_font())
                        .text_size(px(13.))
                        .text_color(if recording { g.accent } else if conflict { crate::ui::colors::danger() } else { g.text })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.shortcut_capture = if this.shortcut_capture == Some(action) { None } else { Some(action) };
                            cx.notify();
                        }))
                        .child(text),
                );
                if current != default {
                    control = control.child(button(g, SharedString::from(format!("sc-reset-{i}")), "↺".into(), cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let default = default.clone();
                        this.change(&set(move |s| *action.get_mut(&mut s.shortcuts) = default.clone()), cx)
                    })));
                }
                row(g, action.label(t), conflict.then_some(t.shortcut_conflict), control)
            })
            .collect();
        out.push(card(g, None, rows));
        let mac = cfg!(target_os = "macos");
        let wheel = |w: ZoomWheel| match w {
            ZoomWheel::Command => format!("{} + {}", if mac { "⌘" } else { "Ctrl" }, t.shortcut_wheel),
            ZoomWheel::Alt => format!("{} + {}", if mac { "⌥" } else { "Alt" }, t.shortcut_wheel),
            ZoomWheel::Off => t.shortcut_wheel_off.to_owned(),
        };
        let conflict = s.text_wheel != ZoomWheel::Off && s.text_wheel == s.zoom_wheel;
        out.push(card(
            g,
            None,
            vec![
                row(g, t.shortcut_wheel_zoom, Some(t.shortcut_wheel_zoom_desc), choice(g, "zoom-wheel", ZoomWheel::ALL.map(|w| (wheel(w), s.zoom_wheel == w, set(move |s| s.shortcuts.zoom_wheel = w))), cx)),
                row(g, t.shortcut_text_wheel, Some(if conflict { t.shortcut_wheel_conflict } else { t.shortcut_text_wheel_desc }), choice(g, "text-wheel", ZoomWheel::ALL.map(|w| (wheel(w), s.text_wheel == w, set(move |s| s.shortcuts.text_wheel = w))), cx)),
            ],
        ));
        if !mac {
            out.push(card(g, Some(t.shortcut_clipboard), vec![row(g, t.shortcut_plain_clipboard, Some(t.shortcut_plain_clipboard_desc), toggle(g, "plain", s.plain_clipboard, set(|s| s.shortcuts.plain_clipboard = !s.shortcuts.plain_clipboard), cx))]));
        }
        let plain = s.plain_clipboard;
        let fixed = [
            (t.copy, if mac { "⌘ C" } else if plain { "Ctrl+C   Ctrl+Shift+C" } else { "Ctrl+Shift+C" }),
            (t.paste, if mac { "⌘ V" } else if plain { "Ctrl+V   Ctrl+Shift+V" } else { "Ctrl+Shift+V" }),
            (t.palette_action, if mac { "⌘ K" } else { "Ctrl+Shift+K" }),
            (t.shortcut_move_pane, if mac { "⌘ ⌥ ← ↑ → ↓" } else { "Ctrl+Alt+← ↑ → ↓" }),
            (t.shortcut_clear_line, if mac { "⌘ ⌫" } else { "Ctrl+U" }),
        ];
        out.push(card(g, Some(t.shortcut_fixed), fixed.into_iter().map(|(label, keys)| row(g, label, None, div().font_family(crate::ui::pane::mono_font()).text_size(px(13.)).text_color(g.muted).child(keys))).collect()));
        out
    }
}

/// The notification delay a step up or down (seconds, on a rough logarithmic scale).
fn step_secs(v: u64, up: bool) -> u64 {
    const STEPS: [u64; 12] = [3, 5, 10, 15, 20, 30, 45, 60, 120, 180, 300, 600];
    let i = STEPS.iter().position(|s| *s >= v).unwrap_or(STEPS.len() - 1);
    let i = if up { (i + usize::from(STEPS[i] <= v)).min(STEPS.len() - 1) } else { i.saturating_sub(1) };
    STEPS[i].clamp(*config::NOTIFY_AFTER_SECS.start(), *config::NOTIFY_AFTER_SECS.end())
}

/// The scrollback a step up or down.
fn step_lines(v: usize, up: bool) -> usize {
    const STEPS: [usize; 9] = [1_000, 2_000, 5_000, 10_000, 20_000, 30_000, 50_000, 75_000, 100_000];
    let i = STEPS.iter().position(|s| *s >= v).unwrap_or(STEPS.len() - 1);
    let i = if up { (i + usize::from(STEPS[i] <= v)).min(STEPS.len() - 1) } else { i.saturating_sub(1) };
    STEPS[i]
}

fn position_name(p: ToastPosition) -> &'static str {
    match p {
        ToastPosition::TopLeft => "↖",
        ToastPosition::TopCenter => "↑",
        ToastPosition::TopRight => "↗",
        ToastPosition::BottomLeft => "↙",
        ToastPosition::BottomCenter => "↓",
        ToastPosition::BottomRight => "↘",
    }
}

fn nav_item(g: &Glass, page: Page, icon: &'static str, label: &'static str, on: bool, cx: &mut Context<Shell>) -> AnyElement {
    div()
        .id(SharedString::from(format!("nav-{page:?}")))
        .h(px(34.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(px(10.))
        .text_size(px(13.5))
        .cursor_pointer()
        .when(on, |d| d.bg(g.picked).font_weight(FontWeight::SEMIBOLD))
        .when(!on, |d| d.hover(|s| s.bg(g.hover)))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_settings(Some(page), cx)))
        .child(div().w(px(22.)).flex().child(crate::ui::icons::icon(icon, 16., if on { g.accent } else { g.muted })))
        .child(label)
        .into_any_element()
}

/// A card of rows, a line between them, with its title above.
impl Shell {
    fn about_page(&mut self, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use crate::update::State;
        let shared = cx.global::<crate::ui::Shared>();
        let (state, busy, progress) = (shared.updater.state(), shared.updater.busy(), shared.updater.progress());
        let logo = div()
            .py(px(18.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.))
            .child(div().font_family("Metal Mania").text_size(px(64.)).text_color(g.accent).child("Ronnie"))
            .child(div().text_size(px(14.)).text_color(g.muted).child(format!("{}  🤘", t.tagline)))
            .into_any_element();
        let muted = |text: String| div().text_size(px(13.)).text_color(g.muted).child(text).into_any_element();
        let mut status: Vec<AnyElement> = Vec::new();
        let installing = matches!(state, State::Installing(_) | State::Installed(_));
        match &state {
            State::Checking => status.push(muted(t.checking.to_owned())),
            State::UpToDate => status.push(muted(t.up_to_date.to_owned())),
            State::Available(a) => {
                status.push(div().text_size(px(13.)).text_color(g.accent).child(t.update_available.replace("{v}", &a.version)).into_any_element());
                let url = a.url.clone();
                status.push(button(g, "release-notes", t.release_notes.to_owned(), move |_, _, _| {
                    if url.starts_with("https://") {
                        crate::terminal::open_url(&url);
                    }
                }));
                let a = a.clone();
                status.push(button(g, "update-now", t.update_now.to_owned(), move |_, _, cx| {
                    let shared = cx.global_mut::<crate::ui::Shared>();
                    shared.update_attempted = true;
                    shared.update_dismissed = None;
                    shared.updater.install(&shared.waker, a.clone());
                }));
            }
            State::Installing(v) => status.push(muted(format!("{}  {}", t.installing.replace("{v}", v), crate::ui::download_text(progress, t)))),
            State::Installed(v) => {
                status.push(muted(t.update_installed.replace("{v}", v)));
                status.push(
                    div()
                        .id("about-restart")
                        .px(px(14.))
                        .py(px(6.))
                        .rounded_full()
                        .bg(g.accent)
                        .text_color(g.on_accent)
                        .text_size(px(13.))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.request_close(super::Closing::Restart, window, cx)))
                        .child(t.restart)
                        .into_any_element(),
                );
            }
            State::Failed(e) => status.push(div().text_size(px(13.)).text_color(crate::ui::colors::danger()).child(format!("{} : {e}", t.update_failed)).into_any_element()),
            State::Idle => {}
        }
        if !installing && !busy {
            status.push(button(g, "check-now", t.check_now.to_owned(), |_, _, cx| {
                let shared = cx.global_mut::<crate::ui::Shared>();
                shared.update_dismissed = None;
                shared.updater.check(&shared.waker);
            }));
        }
        let version = t.version.replace("{v}", crate::update::VERSION);
        let updates = card(
            g,
            Some(t.updates),
            vec![
                row(g, &version, None, div().flex().flex_wrap().justify_end().items_center().gap(px(8.)).max_w(px(460.)).children(status)),
                row(g, t.auto_update, None, toggle(g, "auto-update", self.config.settings.auto_update, set(|s| s.auto_update = !s.auto_update), cx)),
            ],
        );
        let mut out = vec![logo, updates];
        // The download page on floor's server: the latest version for every system, to pass on.
        if let Some(site) = crate::floor::site() {
            let open = site.clone();
            out.push(card(g, Some(t.project), vec![row(g, t.download_page, Some(t.download_page_desc), button(g, "all-releases", t.all_releases.to_owned(), move |_, _, _| crate::terminal::open_url(&open)))]));
        }
        let people = t
            .contributors
            .iter()
            .map(|(login, what)| {
                let url = format!("https://github.com/{login}");
                row(g, &format!("@{login}"), Some(what), button(g, SharedString::from(format!("gh-{login}")), "GitHub".to_owned(), move |_, _, _| crate::terminal::open_url(&url)))
            })
            .collect();
        out.push(card(g, Some(t.contributors_title), people));
        out
    }
}

/// The config file being edited: its text, what it was when opened, what was wrong saving it.
pub(super) struct ConfigEditor {
    area: gpui::Entity<TextArea>,
    base: String,
    error: Option<String>,
    _sub: gpui::Subscription,
}

/// A path, with a button to show it in the file manager.
fn path_line(g: &Glass, id: &'static str, path: Option<std::path::PathBuf>, label: &'static str) -> AnyElement {
    let shown = path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
    let exists = path.as_ref().is_some_and(|p| p.exists());
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().font_family(crate::ui::pane::mono_font()).text_size(px(12.)).text_color(g.muted).child(shown))
        .when(exists, |d| {
            d.child(button(g, id, label.to_owned(), move |_, _, _| {
                if let Some(p) = &path {
                    config::reveal(p);
                }
            }))
        })
        .into_any_element()
}

impl Shell {
    /// ronnie.log, newest at the bottom: copied for a bug report, or cleared.
    fn logs_page(&mut self, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use chrono::TimeZone as _;
        let entries = self.logs.get_or_insert_with(|| std::rc::Rc::new(crate::log::entries())).clone();
        let time = |secs: i64| chrono::Local.timestamp_opt(secs, 0).single().map(|d| d.format("%d/%m/%Y %H:%M:%S").to_string()).unwrap_or_default();
        let (fg, muted, red) = (g.text, g.muted, crate::ui::colors::danger());
        let list: AnyElement = if entries.is_empty() {
            div().p(px(12.)).text_size(px(13.)).text_color(g.muted).child(t.logs_empty).into_any_element()
        } else {
            let shown = entries.clone();
            gpui::uniform_list("log-lines", entries.len(), move |range, _, _| {
                range
                    .map(|i| {
                        let e = &shown[i];
                        div()
                            .flex()
                            .gap(px(12.))
                            .whitespace_nowrap()
                            .child(div().w(px(150.)).flex_none().text_color(muted).child(e.time.map(time).unwrap_or_default()))
                            .child(div().text_color(if e.error { red } else { fg }).child(e.text.clone()))
                    })
                    .collect()
            })
            .track_scroll(self.logs_scroll.clone())
            .h_full()
            .into_any_element()
        };
        let copied = entries.clone();
        let actions = div()
            .flex()
            .justify_end()
            .gap(px(8.))
            .child(button(g, "logs-refresh", t.logs_refresh.to_owned(), {
                let this = cx.entity().downgrade();
                move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.logs = None;
                        this.logs_scrolled = false;
                        cx.notify();
                    });
                }
            }))
            .when(!entries.is_empty(), |d| {
                d.child(button(g, "logs-copy", t.copy.to_owned(), move |_, _, cx| {
                    let text: Vec<String> = copied.iter().map(|e| format!("{}  {}{}", e.time.map(time).unwrap_or_default(), if e.error { "ERROR " } else { "" }, e.text)).collect();
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.join("\n")));
                }))
                .child(
                    div()
                        .id("logs-clear")
                        .px(px(14.))
                        .py(px(6.))
                        .rounded_full()
                        .border_1()
                        .border_color(red)
                        .text_color(red)
                        .text_size(px(13.))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            match crate::log::clear() {
                                Ok(()) => this.logs = Some(std::rc::Rc::new(Vec::new())),
                                Err(e) => this.errors.push(format!("{e:#}")),
                            }
                            cx.notify();
                        }))
                        .child(t.logs_clear),
                )
            });
        // Opened at the bottom: the newest lines.
        if !self.logs_scrolled && !entries.is_empty() {
            self.logs_scrolled = true;
            self.logs_scroll.scroll_to_item(entries.len() - 1, gpui::ScrollStrategy::Top);
        }
        vec![
            div().text_size(px(13.)).text_color(g.muted).child(t.logs_hint).into_any_element(),
            path_line(g, "logs-reveal", crate::log::log_path(), t.reveal_file),
            div().h(px(440.)).p(px(10.)).rounded(px(14.)).bg(g.picked).border_1().border_color(g.edge).font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).child(list).into_any_element(),
            actions.into_any_element(),
        ]
    }

    /// The config file, editable as JSON. Saving checks it first: a mistake is told, never written.
    fn config_page(&mut self, g: &Glass, t: &'static Strings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let current = self.config.to_json();
        if self.config_editor.is_none() {
            let area = cx.new(|cx| {
                let mut a = TextArea::new("", cx);
                a.mono = true;
                a.set_text(current.clone(), cx);
                a
            });
            let sub = cx.subscribe(&area, |_, _, _: &AreaEvent, cx| cx.notify());
            self.config_editor = Some(ConfigEditor { area, base: current.clone(), error: None, _sub: sub });
        }
        let Some(editor) = self.config_editor.as_mut() else { return Vec::new() };
        let text = editor.area.read(cx).text().to_owned();
        if text == editor.base && editor.base != current {
            // Nothing typed: changes made elsewhere followed (a renamed tab, an outside edit…).
            editor.base = current.clone();
            editor.area.update(cx, |a, cx| a.set_text(current.clone(), cx));
        }
        let dirty = text != editor.base;
        let error = editor.error.clone();
        let area = editor.area.clone();
        let save = div()
            .id("config-save")
            .px(px(18.))
            .py(px(7.))
            .rounded_full()
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .when(dirty, |d| d.bg(g.accent).text_color(g.on_accent).cursor_pointer())
            .when(!dirty, |d| d.bg(g.picked).text_color(g.muted))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save_config_text(cx)))
            .child(t.save);
        let revert = div()
            .id("config-revert")
            .px(px(14.))
            .py(px(7.))
            .rounded_full()
            .text_size(px(13.))
            .bg(g.picked)
            .when(!dirty, |d| d.text_color(g.muted))
            .when(dirty, |d| d.cursor_pointer())
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                let current = this.config.to_json();
                if let Some(e) = this.config_editor.as_mut() {
                    e.base = current.clone();
                    e.error = None;
                    e.area.update(cx, |a, cx| a.set_text(current, cx));
                }
                cx.notify();
            }))
            .child(t.revert);
        vec![
            div().text_size(px(13.)).text_color(g.muted).child(t.config_hint).into_any_element(),
            path_line(g, "config-reveal", config::config_path(), t.reveal_file),
            div().h(px(460.)).p(px(10.)).rounded(px(14.)).bg(g.picked).border_1().border_color(g.edge).text_size(px(13.)).child(area).into_any_element(),
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().text_size(px(13.)).text_color(crate::ui::colors::danger()).children(error.map(|e| format!("{} : {e}", t.invalid_json))))
                .child(revert)
                .child(save)
                .into_any_element(),
        ]
    }

    /// The edited config checked, then used and written (or what's wrong with it told).
    fn save_config_text(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.config_editor.as_mut() else { return };
        let text = editor.area.read(cx).text().to_owned();
        if text == editor.base {
            return;
        }
        match Config::from_json(&text) {
            Ok(mut config) => {
                config.normalize();
                editor.error = None;
                let base = self.config_base.clone();
                self.apply_config(config, cx);
                // Given to the other windows and written.
                self.config_base = base;
                self.share_config(cx);
                let shared = cx.global_mut::<crate::ui::Shared>();
                shared.allow_writing();
                let errors = shared.save();
                self.errors.extend(errors);
                // The file as written (formatting normalized, defaults filled in).
                let written = self.config.to_json();
                if let Some(e) = self.config_editor.as_mut() {
                    e.base = written.clone();
                    e.area.update(cx, |a, cx| a.set_text(written, cx));
                }
            }
            Err(e) => editor.error = Some(e.to_string()),
        }
        cx.notify();
    }
}

/// A changelog line: **bold** in the text's color, `code` in monospace (on a light background), the
/// rest muted.
fn change_text(g: &Glass, text: &str) -> gpui::StyledText {
    let (mut bold, mut code) = (false, false);
    let mut plain = String::new();
    let mut runs = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let next = [rest.find("**"), rest.find('`')].into_iter().flatten().min().unwrap_or(rest.len());
        let (chunk, after) = rest.split_at(next);
        if !chunk.is_empty() {
            let mut font = gpui::font(if code { crate::ui::pane::mono_font() } else { crate::ui::ui_font() });
            if bold {
                font.weight = FontWeight::SEMIBOLD;
            }
            let color = if bold || code { g.text } else { g.muted };
            runs.push(gpui::TextRun { len: chunk.len(), font, color, background_color: code.then_some(g.hover), underline: None, strikethrough: None });
        }
        plain.push_str(chunk);
        if let Some(after) = after.strip_prefix("**") {
            bold = !bold;
            rest = after;
        } else if let Some(after) = after.strip_prefix('`') {
            code = !code;
            rest = after;
        } else {
            rest = after;
        }
    }
    gpui::StyledText::new(plain).with_runs(runs)
}

/// « What's new »: the changelog, a card per version, the newest first.
fn changelog_page(g: &Glass, t: &'static Strings) -> Vec<AnyElement> {
    use crate::changelog::{ChangeLine, releases};
    releases()
        .iter()
        .map(|release| {
            let date = chrono::NaiveDate::parse_from_str(release.date, "%Y-%m-%d").map_or_else(|_| release.date.to_owned(), |d| d.format("%d/%m/%Y").to_string());
            let mut title = format!("{}  ·  {date}", release.version);
            if release.version == crate::update::VERSION {
                title.push_str(&format!("  ·  {}", t.changelog_current));
            }
            let lines: Vec<AnyElement> = release
                .lines
                .iter()
                .map(|line| match line {
                    ChangeLine::Heading(h) => div().pt(px(8.)).text_size(px(12.)).font_weight(FontWeight::BOLD).text_color(g.accent).child(*h).into_any_element(),
                    ChangeLine::Item(depth, text) => div()
                        .pl(px(4. + 16. * *depth as f32))
                        .flex()
                        .gap(px(10.))
                        .child(div().mt(px(7.)).size(px(4.)).flex_none().rounded_full().bg(g.muted))
                        .child(div().flex_1().min_w_0().text_size(px(13.)).text_color(g.muted).child(change_text(g, text)))
                        .into_any_element(),
                })
                .collect();
            card(g, Some(&title), vec![div().py(px(12.)).flex().flex_col().gap(px(4.)).children(lines).into_any_element()])
        })
        .collect()
}

/// « Features »: everything Ronnie does, by theme.
fn features_page(g: &Glass, t: &'static Strings) -> Vec<AnyElement> {
    t.features
        .iter()
        .map(|(title, features)| {
            let rows = features
                .iter()
                .map(|(name, what)| div().py(px(10.)).flex().flex_col().gap(px(2.)).child(div().text_size(px(14.)).child(*name)).child(div().text_size(px(12.5)).text_color(g.muted).child(*what)).into_any_element())
                .collect();
            card(g, Some(title), rows)
        })
        .collect()
}

pub(super) fn card(g: &Glass, title: Option<&str>, rows: Vec<AnyElement>) -> AnyElement {
    let n = rows.len();
    let mut body = div().flex().flex_col().rounded(px(18.)).bg(g.hover).border_1().border_color(g.edge).px(px(18.));
    for (i, r) in rows.into_iter().enumerate() {
        body = body.child(r);
        if i + 1 < n {
            body = body.child(div().h(px(1.)).bg(g.edge));
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .when_some(title, |d, t| d.child(div().px(px(4.)).text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(g.muted).child(t.to_uppercase())))
        .child(body)
        .into_any_element()
}

/// A row: its label and what it does on the left, its control on the right.
pub(super) fn row(g: &Glass, label: &str, desc: Option<&str>, control: impl IntoElement) -> AnyElement {
    div()
        .py(px(12.))
        .flex()
        .items_center()
        .gap(px(16.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(label.to_owned()))
                .when_some(desc, |d, desc| d.child(div().text_size(px(12.5)).text_color(g.muted).child(desc.to_owned()))),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

pub(super) fn toggle(g: &Glass, id: impl Into<SharedString>, on: bool, f: Set, cx: &mut Context<Shell>) -> AnyElement {
    div()
        .id(id.into())
        .w(px(42.))
        .h(px(24.))
        .rounded_full()
        .p(px(3.))
        .flex()
        .when(on, |d| d.bg(g.accent).justify_end())
        .when(!on, |d| d.bg(g.picked))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.change(&f, cx)))
        .child(div().size(px(18.)).rounded_full().bg(if on { g.on_accent } else { g.text }))
        .into_any_element()
}

/// Options side by side, the one in use lit.
pub(super) fn choice(g: &Glass, id: &'static str, options: impl IntoIterator<Item = (String, bool, Set)>, cx: &mut Context<Shell>) -> AnyElement {
    let items: Vec<AnyElement> = options
        .into_iter()
        .enumerate()
        .map(|(k, (label, on, f))| {
            div()
                .id(SharedString::from(format!("{id}-{k}")))
                .px(px(12.))
                .py(px(5.))
                .rounded_full()
                .text_size(px(12.5))
                .whitespace_nowrap()
                .cursor_pointer()
                .when(on, |d| d.bg(g.accent).text_color(g.on_accent))
                .when(!on, |d| d.hover(|s| s.bg(g.picked)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.change(&f, cx)))
                .child(label)
                .into_any_element()
        })
        .collect();
    div().flex().flex_wrap().justify_end().gap(px(2.)).p(px(3.)).rounded(px(16.)).bg(g.picked).max_w(px(420.)).children(items).into_any_element()
}

/// The fonts to pick from, each shown as it is: its name and a sample written in it (and a comment in
/// italics, for the code's). Each: its family, the name shown, whether it's in use, what picks it.
fn font_row(g: &Glass, id: &'static str, label: &str, desc: &str, sample: (&'static str, Option<&'static str>), fonts: impl IntoIterator<Item = (&'static str, &'static str, bool, Set)>, cx: &mut Context<Shell>) -> AnyElement {
    let cards: Vec<AnyElement> = fonts
        .into_iter()
        .enumerate()
        .map(|(k, (family, name, on, f))| {
            let line = |s: &'static str| div().text_size(px(12.5)).text_color(g.muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(s);
            div()
                .id(SharedString::from(format!("{id}-{k}")))
                .w(px(196.))
                .flex_grow()
                .px(px(14.))
                .py(px(10.))
                .rounded(px(12.))
                .border_1()
                .border_color(if on { g.accent } else { g.edge })
                .bg(if on { g.picked } else { g.hover })
                .cursor_pointer()
                .hover(|s| s.bg(g.picked))
                .flex()
                .flex_col()
                .gap(px(3.))
                .font_family(family)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.change(&f, cx)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_1().min_w_0().text_size(px(16.)).font_weight(FontWeight::BOLD).whitespace_nowrap().overflow_hidden().text_ellipsis().child(name))
                        .when(on, |d| d.child(crate::ui::icons::icon("check", 14., g.accent))),
                )
                .child(line(sample.0))
                .when_some(sample.1, |d, s| d.child(line(s).italic()))
                .into_any_element()
        })
        .collect();
    div()
        .py(px(12.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(label.to_owned()))
                .child(div().text_size(px(12.5)).text_color(g.muted).child(desc.to_owned())),
        )
        .child(div().flex().flex_wrap().gap(px(8.)).children(cards))
        .into_any_element()
}

/// A value with − and + on each side.
pub(super) fn stepper(g: &Glass, id: &'static str, text: String, down: Set, up: Set, cx: &mut Context<Shell>) -> AnyElement {
    let side = |k: &'static str, glyph: &'static str, f: Set, cx: &mut Context<Shell>| {
        div()
            .id(SharedString::from(format!("{id}-{k}")))
            .size(px(28.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(g.picked))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.change(&f, cx)))
            .child(glyph)
    };
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .p(px(3.))
        .rounded_full()
        .bg(g.picked)
        .child(side("down", "−", down, cx))
        .child(div().min_w(px(70.)).flex().justify_center().font_family(crate::ui::pane::mono_font()).text_size(px(13.)).child(text))
        .child(side("up", "+", up, cx))
        .into_any_element()
}

pub(super) fn button(g: &Glass, id: impl Into<SharedString>, label: String, on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static) -> AnyElement {
    div().id(id.into()).px(px(14.)).py(px(6.)).rounded_full().bg(g.picked).text_size(px(13.)).cursor_pointer().hover(|s| s.bg(g.hover)).on_click(on_click).child(label).into_any_element()
}
