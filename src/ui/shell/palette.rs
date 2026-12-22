//! The palette (⌘ K): everything Ronnie can do from the keyboard, found by typing a few letters —
//! the tabs open, the profiles, SSH hosts and databases, the actions with their shortcut, and the
//! saved commands (written at the prompt of the pane in front). With a music server set, the artists,
//! albums and songs matching too (asked of the server once the typing pauses).

use gpui::{ClickEvent, Context, Entity, FontWeight, SharedString, Subscription, Window, div, prelude::*, px};

use super::panebar::PaneAction;
use super::{Shell, glass_panel, with_alpha_hsla};
use crate::pane::Direction;
use crate::ui::Look;
use crate::ui::field::{Field, FieldEvent};

pub(super) struct Palette {
    field: Entity<Field>,
    selected: usize,
    /// The music server's answer, and the words it was for.
    music: Option<(String, crate::subsonic::Found)>,
    _sub: Subscription,
}

/// The typing paused this long: the music server asked.
const MUSIC_PAUSE: std::time::Duration = std::time::Duration::from_millis(300);

/// What a line of the palette does.
#[derive(Clone)]
enum Do {
    Pane(PaneAction),
    NewTab,
    NewWindow,
    Split(Direction),
    ClosePane,
    ReopenTab,
    Zoom,
    Stage(crate::config::Stage),
    Find(bool),
    Clear,
    Procs,
    Disk,
    Island,
    Text(f32),
    Artist(String),
    Album(String),
    Song(crate::subsonic::Song),
    MusicSearch(String),
}

struct Line {
    /// What kind of line it is ("Onglet", "SSH"…), shown on the left.
    kind: &'static str,
    label: String,
    hint: String,
    action: Do,
}

impl Shell {
    pub(super) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            self.focus_pane(window, cx);
            cx.notify();
            return;
        }
        let t = self.config.settings.language.strings();
        let field = cx.new(|cx| Field::new(t.palette_hint, cx));
        let sub = cx.subscribe_in(&field, window, |this, _, ev: &FieldEvent, window, cx| {
            let Some(p) = this.palette.as_mut() else { return };
            match ev {
                FieldEvent::Tab => {}
                FieldEvent::Changed => {
                    p.selected = 0;
                    this.palette_music(cx);
                }
                FieldEvent::Up => p.selected = p.selected.saturating_sub(1),
                FieldEvent::Down => p.selected += 1,
                FieldEvent::Cancel => {
                    this.palette = None;
                    this.focus_pane(window, cx);
                }
                FieldEvent::Submit { .. } => {
                    let lines = this.palette_lines(cx);
                    let index = this.palette.as_ref().map_or(0, |p| p.selected).min(lines.len().saturating_sub(1));
                    if let Some(line) = lines.into_iter().nth(index) {
                        this.palette_run(line.action, window, cx);
                    }
                }
            }
            cx.notify();
        });
        window.focus(&field.read(cx).focus.clone());
        self.palette = Some(Palette { field, selected: 0, music: None, _sub: sub });
        cx.notify();
    }

    /// The music server asked for what is typed, once the typing pauses (2 letters at least).
    fn palette_music(&mut self, cx: &mut Context<Self>) {
        if self.config.settings.hidden_categories.contains(&crate::config::Category::Music) {
            return;
        }
        let Some(server) = super::musicdata::configured_server(&self.config.settings) else { return };
        let Some(p) = self.palette.as_ref() else { return };
        let query = p.field.read(cx).text().trim().to_owned();
        if query.chars().count() < 2 {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MUSIC_PAUSE).await;
            // Still what is typed: asked.
            let still = this.update(cx, |this, cx| this.palette.as_ref().is_some_and(|p| p.field.read(cx).text().trim() == query)).unwrap_or(false);
            if !still {
                return;
            }
            let q = query.clone();
            let found = cx.background_executor().spawn(async move { server.search(&q) }).await;
            let _ = this.update(cx, |this, cx| {
                if let (Some(p), Ok(found)) = (this.palette.as_mut(), found)
                    && p.field.read(cx).text().trim() == query
                {
                    p.music = Some((query, found));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn palette_run(&mut self, action: Do, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.focus_pane(window, cx);
        match action {
            Do::Pane(a) => self.pane_action(a, window, cx),
            Do::NewTab => self.new_tab(window, cx),
            Do::Procs => self.open_procs(window, cx),
            Do::Disk => self.open_disk(window, cx),
            Do::NewWindow => {
                let at = self.window_state.map(|w| crate::config::WindowState { x: w.x + 36.0, y: w.y + 36.0, maximized: false, fullscreen: false, ..w });
                crate::ui::open_window(Vec::new(), 0, at, Vec::new(), cx);
            }
            Do::Split(side) => self.split(side, window, cx),
            Do::ClosePane => self.close_pane(window, cx),
            Do::ReopenTab => self.reopen_tab(window, cx),
            Do::Zoom => self.toggle_zoom(cx),
            Do::Stage(stage) => self.set_stage(stage, window, cx),
            Do::Find(text) => self.open_search(text, window, cx),
            Do::Clear => {
                if let Some(p) = self.tabs.get(self.active).and_then(|t| t.panes.get(&t.focused)) {
                    p.update(cx, |p, cx| {
                        p.term.clear();
                        cx.notify();
                    });
                }
            }
            Do::Island => self.island_shown = !self.island_shown,
            Do::Text(step) => self.text_by(step, cx),
            Do::Artist(id) => self.open_music(Some(super::musicdata::View::Artist(id)), window, cx),
            Do::Album(id) => self.open_music(Some(super::musicdata::View::Album(id)), window, cx),
            Do::MusicSearch(q) => self.open_music(Some(super::musicdata::View::Search(q)), window, cx),
            Do::Song(song) => {
                let name = song.title.clone();
                self.music_act(super::musicpage::MusicAct::Play(std::rc::Rc::new(vec![song]), 0, name), window, cx);
            }
        }
        cx.notify();
    }

    /// Every line, then those matching what was typed (each word somewhere in the line).
    fn palette_lines(&self, cx: &gpui::App) -> Vec<Line> {
        let t = self.config.settings.language.strings();
        let s = &self.config.settings.shortcuts;
        let mut all = Vec::new();
        for (i, tab) in self.tabs.iter().enumerate() {
            all.push(Line { kind: t.palette_tab, label: tab.title(cx), hint: if i < 8 { format!("⌘ {}", i + 1) } else { String::new() }, action: Do::Pane(PaneAction::ShowTabAt(i)) });
        }
        for p in &self.config.profiles {
            all.push(Line { kind: t.palette_profile, label: p.name(t.untitled).to_owned(), hint: String::new(), action: Do::Pane(PaneAction::OpenItem(p.id)) });
        }
        for h in &self.config.ssh {
            all.push(Line { kind: "SSH", label: h.name.clone(), hint: h.address(), action: Do::Pane(PaneAction::OpenItem(h.id)) });
        }
        for c in &self.config.databases {
            all.push(Line { kind: "BDD", label: c.name.clone(), hint: c.address(), action: Do::Pane(PaneAction::OpenItem(c.id)) });
        }
        let act = |label: &str, hint: String, action: Do| Line { kind: t.palette_action, label: label.to_owned(), hint, action };
        all.extend([
            act(t.shortcut_new_tab, s.new_tab.label(), Do::NewTab),
            act(t.new_window, s.new_window.label(), Do::NewWindow),
            act(t.split_right, s.split_right.label(), Do::Split(Direction::Right)),
            act(t.split_down, s.split_down.label(), Do::Split(Direction::Down)),
            act(t.split_left, String::new(), Do::Split(Direction::Left)),
            act(t.split_up, String::new(), Do::Split(Direction::Up)),
            act(t.close_pane, s.close_pane.label(), Do::ClosePane),
            act(t.shortcut_reopen, s.reopen_tab.label(), Do::ReopenTab),
            act(t.shortcut_zoom_pane, s.zoom_pane.label(), Do::Zoom),
            act(t.search_text, s.find_text.label(), Do::Find(true)),
            act(t.search_commands, s.find_commands.label(), Do::Find(false)),
            act(t.shortcut_clear_pane, s.clear_pane.label(), Do::Clear),
            act(t.procs_tool, String::new(), Do::Procs),
            act(t.disk_title, String::new(), Do::Disk),
            act(t.toggle_sidebar, s.toggle_sidebar.label(), Do::Island),
            act(t.shortcut_text_bigger, s.text_bigger.label(), Do::Text(1.0)),
            act(t.shortcut_text_smaller, s.text_smaller.label(), Do::Text(-1.0)),
            act(t.shortcut_text_reset, s.text_reset.label(), Do::Text(0.0)),
        ]);
        if self.staged() {
            use crate::config::Stage;
            all.extend([
                act(t.stage_pile, String::new(), Do::Stage(Stage::Pile)),
                act(t.stage_gallery, String::new(), Do::Stage(Stage::Gallery)),
                act(t.stage_grid, String::new(), Do::Stage(Stage::Grid)),
            ]);
        }
        if let Some(tab) = self.tabs.get(self.active) {
            let id = tab.focused;
            for (name, command) in self.saved_commands(self.active) {
                let label = name.unwrap_or_else(|| command.replace('\n', " ⏎ "));
                all.push(Line { kind: t.commands, label, hint: String::new(), action: Do::Pane(PaneAction::Insert(id, command)) });
            }
        }
        let query = self.palette.as_ref().map(|p| p.field.read(cx).text().to_lowercase()).unwrap_or_default();
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut lines: Vec<Line> = all
            .into_iter()
            .filter(|l| {
                let text = format!("{} {} {}", l.kind, l.label, l.hint).to_lowercase();
                words.iter().all(|w| text.contains(w))
            })
            .take(60)
            .collect();
        // The music found for these words (already matched by the server).
        if let Some((q, found)) = self.palette.as_ref().and_then(|p| p.music.as_ref()).filter(|(q, _)| q.to_lowercase() == query.trim()) {
            for a in found.artists.iter().take(5) {
                lines.push(Line { kind: t.palette_artist, label: a.name.clone(), hint: String::new(), action: Do::Artist(a.id.clone()) });
            }
            for a in found.albums.iter().take(5) {
                let hint = if a.year > 0 { format!("{} · {}", a.artist, a.year) } else { a.artist.clone() };
                lines.push(Line { kind: t.palette_album, label: a.name.clone(), hint, action: Do::Album(a.id.clone()) });
            }
            for s in found.songs.iter().take(8) {
                lines.push(Line { kind: t.palette_song, label: s.title.clone(), hint: s.artist.clone(), action: Do::Song(s.clone()) });
            }
            if !found.artists.is_empty() || !found.albums.is_empty() || !found.songs.is_empty() {
                lines.push(Line { kind: t.music_nav, label: t.palette_music_all.replace("{q}", q), hint: String::new(), action: Do::MusicSearch(q.clone()) });
            }
        }
        lines
    }

    /// The palette, at the top of the window over a veil.
    pub(super) fn palette_box(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let palette = self.palette.as_ref()?;
        let g = cx.global::<Look>().glass.clone();
        let lines = self.palette_lines(cx);
        let selected = palette.selected.min(lines.len().saturating_sub(1));
        let t = self.config.settings.language.strings();
        let rows: Vec<_> = lines
            .into_iter()
            .enumerate()
            .map(|(i, line)| {
                let on = i == selected;
                let action = line.action.clone();
                div()
                    .id(("pal", i))
                    .h(px(36.))
                    .px(px(12.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .rounded(px(10.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(g.picked))
                    .hover(|s| s.bg(g.hover))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.palette_run(action.clone(), window, cx)))
                    .child(div().w(px(80.)).flex_none().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(if on { g.accent } else { g.muted }).child(line.kind.to_uppercase()))
                    .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(line.label))
                    .child(div().flex_none().font_family(crate::ui::pane::mono_font()).text_size(px(11.5)).text_color(g.muted).child(line.hint))
                    .into_any_element()
            })
            .collect();
        let empty = rows.is_empty();
        Some(
            div()
                .id("palette-veil")
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(gpui::hsla(0., 0., 0., 0.25))
                .flex()
                .justify_center()
                .pt(px(90.))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.palette = None;
                        this.focus_pane(window, cx);
                        cx.notify();
                    }),
                )
                .child(
                    glass_panel(&g)
                        .id("palette")
                        .w(px(620.))
                        .max_h(px(520.))
                        .p(px(10.))
                        .rounded(px(22.))
                        .bg(with_alpha_hsla(g.panel, 0.97))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(div().px(px(12.)).py(px(10.)).rounded(px(14.)).bg(g.hover).border_1().border_color(with_alpha_hsla(g.accent, 0.6)).text_size(px(15.)).child(palette.field.clone()))
                        .child(div().id("pal-list").flex().flex_col().gap(px(2.)).overflow_y_scroll().children(rows))
                        .when(empty, |d| d.child(div().px(px(12.)).py(px(8.)).text_color(g.muted).child(SharedString::from(t.search_none)))),
                )
                .into_any_element(),
        )
    }
}
