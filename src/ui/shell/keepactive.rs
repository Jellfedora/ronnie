//! The window of `crate::awake`'s settings. Hidden: in no menu, opened only by its own keys (⌘ ⌥ ⇧ A;
//! Windows: Ctrl ⇧ F12). As egui's (app/popups.rs's keep_active_window).

use gpui::{
    AnyElement, ClickEvent, Context, Entity, FontWeight, KeyDownEvent, MouseButton, SharedString,
    Subscription, Window, div, prelude::*, px,
};

use super::dbpage::{chip, field_box};
use super::settings::{set, toggle};
use super::{Shell, glass_panel};
use crate::ui::Look;
use crate::ui::colors;
use crate::ui::field::{Field, FieldEvent};

/// The window open: a field for each end of each range of hours.
pub(super) struct KeepDialog {
    ranges: Vec<(Entity<Field>, Entity<Field>)>,
    _subs: Vec<Subscription>,
}

fn hhmm(v: u16) -> String {
    format!("{:02}:{:02}", v / 60, v % 60)
}

/// "9", "9:30", "9h30" → minutes since midnight.
fn parse(s: &str) -> Option<u16> {
    let s = s.trim();
    let (h, m) = s.split_once([':', 'h', 'H']).unwrap_or((s, "0"));
    let (h, m) = (
        h.trim().parse::<u16>().ok()?,
        if m.trim().is_empty() {
            0
        } else {
            m.trim().parse::<u16>().ok()?
        },
    );
    (h <= 24 && m < 60).then(|| (h * 60 + m).min(1440))
}

impl Shell {
    /// Its keys: the window opened, or closed.
    pub(super) fn keep_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let hit = if cfg!(windows) {
            m.control && m.shift && !m.alt && k.key == "f12"
        } else {
            m.secondary() && m.alt && m.shift && k.key.eq_ignore_ascii_case("a")
        };
        if hit {
            if self.keep.is_some() {
                self.close_keep(window, cx);
            } else {
                self.open_keep(window, cx);
            }
            return true;
        }
        if self.keep.is_some() && k.key == "escape" {
            self.close_keep(window, cx);
            return true;
        }
        false
    }

    pub(super) fn open_keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut ranges = Vec::new();
        let mut subs = Vec::new();
        for (i, (from, to)) in self
            .config
            .settings
            .keep_active
            .ranges
            .clone()
            .into_iter()
            .enumerate()
        {
            let mut pair = Vec::new();
            for (end, v) in [(0, from), (1, to)] {
                let field = cx.new(|cx| {
                    let mut f = Field::new("09:00", cx);
                    f.set_text(hhmm(v), cx);
                    f
                });
                subs.push(cx.subscribe_in(
                    &field,
                    window,
                    move |this, field, ev: &FieldEvent, window, cx| {
                        if let FieldEvent::Changed = ev
                            && let Some(v) = parse(field.read(cx).text())
                            && let Some(r) = this.config.settings.keep_active.ranges.get_mut(i)
                        {
                            if end == 0 {
                                r.0 = v
                            } else {
                                r.1 = v
                            }
                            cx.notify();
                        }
                        if let FieldEvent::Cancel = ev {
                            this.close_keep(window, cx);
                        }
                    },
                ));
                pair.push(field);
            }
            let to = pair.pop();
            let from = pair.pop();
            if let (Some(from), Some(to)) = (from, to) {
                ranges.push((from, to));
            }
        }
        self.keep = Some(KeepDialog {
            ranges,
            _subs: subs,
        });
        window.focus(&self.focus);
        cx.notify();
    }

    fn close_keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.keep.take().is_some() {
            for r in &mut self.config.settings.keep_active.ranges {
                r.1 = r.1.max(r.0);
            }
        }
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// The fields made again (a range added or removed).
    fn keep_ranges_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_keep(window, cx);
    }

    pub(super) fn keep_box(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.keep.as_ref()?;
        let g = cx.global::<Look>().glass;
        let t = self.config.settings.language.strings();
        let keep = &self.config.settings.keep_active;
        let on = keep.enabled;
        let label = |s: &str| {
            div()
                .pt(px(12.))
                .pb(px(6.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(s.to_owned())
        };
        let days = div().flex().gap(px(6.)).children(
            keep.days
                .iter()
                .zip(t.keep_day_letters)
                .enumerate()
                .map(|(i, (day, letter))| {
                    let picked = *day;
                    div()
                        .id(("keep-day", i))
                        .w(px(32.))
                        .h(px(26.))
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.))
                        .cursor_pointer()
                        .when(picked, |d| d.bg(g.accent).text_color(g.on_accent))
                        .when(!picked, |d| {
                            d.bg(g.hover)
                                .border_1()
                                .border_color(g.edge)
                                .hover(|s| s.bg(g.picked))
                        })
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.config.settings.keep_active.days[i] ^= true;
                            cx.notify();
                        }))
                        .child(*letter)
                }),
        );
        let ranges =
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(dialog.ranges.iter().enumerate().map(|(i, (from, to))| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(field_box(&g, from.clone()).w(px(70.)))
                        .child("→")
                        .child(field_box(&g, to.clone()).w(px(70.)))
                        .child(
                            div()
                                .id(("keep-x", i))
                                .size(px(24.))
                                .rounded(px(6.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(g.hover))
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    if i < this.config.settings.keep_active.ranges.len() {
                                        this.config.settings.keep_active.ranges.remove(i);
                                    }
                                    this.keep_ranges_changed(window, cx);
                                }))
                                .child(crate::ui::icons::icon("x", 13., g.muted)),
                        )
                }));
        let add = chip(&g, "keep-add", t.keep_add).on_click(cx.listener(
            |this, _: &ClickEvent, window, cx| {
                let ranges = &mut this.config.settings.keep_active.ranges;
                let start = ranges.last().map_or(9 * 60, |r| r.1.min(23 * 60));
                ranges.push((start, (start + 60).min(1440)));
                this.keep_ranges_changed(window, cx);
            },
        ));
        let (state, color) = match (on, crate::awake::active_now(keep)) {
            (false, _) => (t.keep_off, g.muted),
            (true, true) => (t.keep_now_on, colors::success()),
            (true, false) => (t.keep_now_paused, gpui::hsla(0.11, 0.85, 0.6, 1.0)),
        };
        let access = (on && !crate::awake::accessibility_allowed()).then(|| {
            div()
                .pt(px(6.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(g.muted)
                        .child(t.keep_accessibility),
                )
                .child(
                    chip(&g, "keep-access", t.keep_open_accessibility)
                        .on_click(|_, _, _| crate::awake::open_accessibility_settings()),
                )
        });
        let settings = div()
            .when(!on, |d| d.opacity(0.45))
            .child(label(t.keep_days))
            .child(days)
            .child(label(t.keep_hours))
            .child(ranges)
            .when(on, |d| d.child(div().pt(px(8.)).flex().child(add)));
        let body = glass_panel(&g)
            .id("keep-box")
            .w(px(420.))
            .p(px(20.))
            .rounded(px(18.))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(17.))
                            .font_weight(FontWeight::BOLD)
                            .child(t.keep_title),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(g.muted)
                            .child(t.keep_enabled),
                    )
                    .child(toggle(
                        &g,
                        "keep-on",
                        on,
                        set(|s| s.keep_active.enabled = !s.keep_active.enabled),
                        cx,
                    )),
            )
            .child(
                div()
                    .pt(px(6.))
                    .text_size(px(12.5))
                    .text_color(g.muted)
                    .child(t.keep_desc),
            )
            .child(settings)
            .child(
                div()
                    .pt(px(12.))
                    .text_size(px(12.5))
                    .text_color(color)
                    .child(SharedString::from(format!("●  {state}"))),
            )
            .children(access)
            .child(div().pt(px(14.)).flex().justify_end().child(
                chip(&g, "keep-close", t.close).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.close_keep(window, cx)),
                ),
            ));
        Some(
            div()
                .id("keep")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .bg(gpui::hsla(0., 0., 0., 0.4))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_keep(window, cx)),
                )
                .child(body)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn hours_typed() {
        assert_eq!(parse("9"), Some(540));
        assert_eq!(parse("9:30"), Some(570));
        assert_eq!(parse("14h"), Some(840));
        assert_eq!(parse("24:00"), Some(1440));
        assert_eq!(parse("25"), None);
        assert_eq!(parse("9:75"), None);
    }
}
