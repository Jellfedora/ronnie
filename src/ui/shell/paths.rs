//! Path suggestions at a local prompt: the word being typed (told by Ronnie's zsh integration, read
//! from the screen for PowerShell) completed from the files and folders it names, listed under the
//! cursor. → takes the one shown, ↑ ↓ pick one (Enter then takes it), Escape puts them away until the
//! line changes. See `crate::complete`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{AnyElement, BoxShadow, ClickEvent, Context, KeyDownEvent, Window, div, point, prelude::*, px};

use super::{Shell, glass_panel, with_alpha_hsla};
use crate::complete;
use crate::ui::Look;

/// The suggestions for the line typed in the focused pane.
pub(super) struct Suggest {
    line: String,
    prefix: String,
    items: Vec<(String, bool)>,
}

/// What the suggestions remember between frames.
#[derive(Default)]
pub(super) struct PathState {
    /// Each folder listed, and when (listed again past two seconds).
    cache: std::collections::HashMap<PathBuf, (Instant, Vec<(String, bool)>)>,
    /// The line the pick is for, the one picked, and whether it was picked with the arrows.
    pick: (String, usize, bool),
    /// Escape (or a click elsewhere) put the list away for this line.
    dismissed: Option<String>,
}

impl Shell {
    /// The suggestions for what is typed in the focused local pane, if any.
    fn suggest(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<Suggest> {
        if !self.config.settings.path_suggestions || self.confirm.is_some() || self.backup.is_some() || self.editor.is_some() {
            return None;
        }
        let tab = self.tabs.get(self.active)?;
        if tab.ssh.is_some() {
            return None;
        }
        let pane = tab.panes.get(&tab.focused)?.read(cx);
        if pane.term.scrolled_back() || !pane.focus.is_focused(window) {
            return None;
        }
        let (line, end) = pane.term.typed_input()?;
        if !end || self.paths.dismissed.as_deref() == Some(line.as_str()) {
            return None;
        }
        let cwd = pane.term.cwd()?;
        let home = directories::BaseDirs::new()?.home_dir().to_path_buf();
        let wanted = if cfg!(windows) { complete::parse_windows(&line, &cwd, &home) } else { complete::parse(&line, &cwd, &home) }?;
        let cache = &mut self.paths.cache;
        if !cache.get(&wanted.dir).is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(2)) {
            if cache.len() > 64 {
                cache.clear();
            }
            cache.insert(wanted.dir.clone(), (Instant::now(), complete::list(&wanted.dir)));
        }
        let items: Vec<(String, bool)> = complete::matching(&cache[&wanted.dir].1, &wanted.prefix, 6, cfg!(windows), wanted.dirs_only).into_iter().cloned().collect();
        if items.is_empty() {
            return None;
        }
        if self.paths.pick.0 != line {
            self.paths.pick = (line.clone(), 0, false);
        }
        self.paths.pick.1 = self.paths.pick.1.min(items.len() - 1);
        Some(Suggest { line, prefix: wanted.prefix, items })
    }

    /// The keys of the list while it shows; true when one was used.
    pub(super) fn path_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let plain = !m.control && !m.platform && !m.shift && !m.function;
        if !plain || !matches!(k.key.as_str(), "up" | "down" | "right" | "enter" | "escape") {
            return false;
        }
        let Some(s) = self.suggest(window, cx) else { return false };
        let n = s.items.len();
        let (_, pick, chosen) = &mut self.paths.pick;
        match k.key.as_str() {
            // While the list shows, ↑ ↓ move in it (the shell's history is one Escape away).
            "down" => (*pick, *chosen) = ((*pick + 1) % n, true),
            "up" => (*pick, *chosen) = ((*pick + n - 1) % n, true),
            // → takes the one shown; Enter only one picked with the arrows (else it runs the line).
            "right" if !m.alt => {
                let i = *pick;
                self.take_path(&s, i, cx);
            }
            "enter" if *chosen && !m.alt => {
                let i = *pick;
                self.take_path(&s, i, cx);
            }
            "escape" if !m.alt => self.paths.dismissed = Some(s.line.clone()),
            _ => return false,
        }
        cx.notify();
        true
    }

    fn take_path(&mut self, s: &Suggest, i: usize, cx: &mut Context<Self>) {
        let Some((name, is_dir)) = s.items.get(i) else { return };
        // PowerShell's escapes on Windows.
        let text = if cfg!(windows) { complete::completion_windows(name, &s.prefix, *is_dir) } else { complete::completion(name, &s.prefix, *is_dir) };
        if let Some(p) = self.tabs.get(self.active).and_then(|t| t.panes.get(&t.focused)) {
            p.update(cx, |p, _| p.term.type_text(&text));
        }
        self.paths.pick.2 = false;
    }

    /// The list, under the word being typed.
    pub(super) fn paths_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.suggest(window, cx)?;
        let tab = self.tabs.get(self.active)?;
        let (at, cell) = tab.panes.get(&tab.focused)?.read(cx).cursor_bounds();
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let pick = self.paths.pick.1;
        let x = at.x - px(s.prefix.chars().count() as f32 * cell[0]) - px(8.);
        let y = at.y + px(cell[1] + 4.);
        let rows: Vec<AnyElement> = s
            .items
            .iter()
            .enumerate()
            .map(|(i, (name, is_dir))| {
                let on = i == pick;
                div()
                    .id(("path", i))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(with_alpha_hsla(g.accent, 0.25)))
                    .hover(|d| d.bg(g.hover))
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if let Some(s) = this.suggest(window, cx) {
                            this.take_path(&s, i, cx);
                        }
                        this.focus_pane(window, cx);
                        cx.notify();
                    }))
                    .child(crate::ui::icons::icon(if *is_dir { "folder" } else { "file" }, 14., if *is_dir { g.accent } else { g.muted }))
                    .child(div().font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).child(if *is_dir { format!("{name}/") } else { name.clone() }))
                    .into_any_element()
            })
            .collect();
        let line = s.line.clone();
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(
                    glass_panel(&g)
                        .id("paths")
                        .occlude()
                        .absolute()
                        .left(x)
                        .top(y)
                        .p(px(6.))
                        .rounded(px(12.))
                        .bg(with_alpha_hsla(g.panel, 0.97))
                        .shadow(vec![BoxShadow { color: gpui::hsla(0., 0., 0., 0.35), offset: point(px(0.), px(10.)), blur_radius: px(28.), spread_radius: px(0.) }])
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        // A click elsewhere puts them away, like Escape, until the line changes.
                        .on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                            this.paths.dismissed = Some(line.clone());
                            cx.notify();
                        }))
                        .children(rows)
                        .child(div().px(px(8.)).pt(px(3.)).text_size(px(11.)).text_color(g.muted).child(t.path_suggest_hint)),
                )
                .into_any_element(),
        )
    }
}
