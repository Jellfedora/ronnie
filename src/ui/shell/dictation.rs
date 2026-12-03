//! Dictation to Claude Code: what is said into the microphone typed in the pane where Claude runs, then
//! Enter, sentence after sentence, until "stop micro" (see `crate::voice`). Started by the dictation
//! shortcut (pressed, or held down while speaking) or the microphone of the pane's bar (macOS, Windows).
//! As egui's (app/popups.rs's poll_dictation, app/mod.rs's dictate_shortcut).

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, ClickEvent, Context, Entity, KeyUpEvent, MouseButton, SharedString, Window, div,
    prelude::*, px,
};

use super::{Shell, with_alpha_hsla};
use crate::i18n::Lang;
use crate::pane::PaneId;
use crate::ui::colors::Glass;
use crate::voice::{self, Dictation, Order, Outcome};

/// The dictation of a window.
#[derive(Default)]
pub(super) struct Dictating {
    /// Listening, for that pane.
    now: Option<(PaneId, Dictation)>,
    /// Enter to type in that pane, a moment after the sentence (Claude takes it as typed, not pasted).
    enter: Option<(PaneId, Instant)>,
    /// What is heard now is the last: listening stops after it.
    last: bool,
    /// Characters typed by dictation but not sent yet ("nouvelle ligne"): what "annule" takes back.
    typed: usize,
    /// The shortcut is held down since then: let go of after a moment, listening stops.
    hold: Option<Instant>,
}

impl Shell {
    fn pane_entity(&self, id: PaneId) -> Option<Entity<super::TermPane>> {
        self.tabs.iter().find_map(|t| t.panes.get(&id).cloned())
    }

    /// Whether Claude Code runs in the foreground of that pane (a local one).
    fn claude_in(&self, id: PaneId, cx: &mut Context<Self>) -> bool {
        let local = self
            .tabs
            .iter()
            .find(|t| t.panes.contains_key(&id))
            .is_some_and(|t| t.ssh.is_none());
        local
            && self.pane_entity(id).is_some_and(|p| {
                p.update(cx, |p, _| {
                    p.term.live_program().is_some_and(crate::claude::is_claude)
                })
            })
    }

    /// Starts listening for that pane, in the interface's language.
    fn start_dictation(&mut self, pane: PaneId) {
        let language = match self.config.settings.language {
            Lang::Fr => "fr-FR",
            Lang::En => "en-US",
        };
        let waker = self.waker.clone();
        self.dictating.now = Some((
            pane,
            Dictation::start(language, Arc::new(move || waker.request_repaint())),
        ));
    }

    /// The dictation shortcut: starts listening in the focused pane when Claude Code runs there (held
    /// down, until it is let go of); pressed again, what was heard goes and listening stops.
    pub(super) fn dictate_shortcut(&mut self, cx: &mut Context<Self>) {
        // Held down: the key repeats.
        if self.dictating.hold.is_some() {
            return;
        }
        if self.dictating.now.is_some() {
            self.finish_dictation();
            cx.notify();
            return;
        }
        let Some(pane) = self.tabs.get(self.active).map(|t| t.focused) else {
            return;
        };
        if voice::supported() && self.claude_in(pane, cx) {
            self.start_dictation(pane);
            self.dictating.hold = Some(Instant::now());
            cx.notify();
        }
    }

    /// A key let go of: the dictation shortcut held down, listening stops (a short press keeps it on).
    pub(super) fn dictation_key_up(&mut self, ev: &KeyUpEvent, cx: &mut Context<Self>) {
        let Some(since) = self.dictating.hold else {
            return;
        };
        let Some(chord) = self.config.settings.shortcuts.dictate.chord() else {
            return;
        };
        if ev.keystroke.key.to_ascii_lowercase() != crate::ui::keys::gpui_key(&chord.key) {
            return;
        }
        self.dictating.hold = None;
        if since.elapsed() >= Duration::from_millis(400) {
            self.finish_dictation();
            cx.notify();
        }
    }

    /// What was heard goes, then listening stops.
    fn finish_dictation(&mut self) {
        if let Some((_, d)) = &mut self.dictating.now {
            d.finish();
            self.dictating.last = true;
        }
    }

    /// The microphone of a pane's bar: listening there, or dropped (nothing sent).
    fn mic_click(&mut self, id: PaneId, cx: &mut Context<Self>) {
        if self.dictating.now.as_ref().is_some_and(|(p, _)| *p == id) {
            self.dictating.now = None;
            self.dictating.typed = 0;
        } else {
            self.start_dictation(id);
        }
        cx.notify();
    }

    /// Every frame: once the user stops talking, what they said is typed in the pane, then Enter, and
    /// listening starts again, until they say "stop micro" (or let go of the shortcut).
    pub(super) fn dictation_poll(&mut self, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        if let Some((pane, _)) = &self.dictating.now {
            let pane = *pane;
            // Claude Code quit, or the pane closed: nobody to dictate to any more.
            if !self.claude_in(pane, cx) {
                self.dictating = Dictating::default();
                return;
            }
            self.waker.request_repaint_after(Duration::from_millis(50));
            let outcome = self.dictating.now.as_mut().and_then(|(_, d)| d.poll());
            if let Some(outcome) = outcome {
                self.dictating.now = None;
                let last = std::mem::take(&mut self.dictating.last);
                let mut again = !last;
                let term = self.pane_entity(pane);
                match outcome {
                    Outcome::Text(text) => {
                        let (text, order) = voice::order(&text);
                        again &= order != Order::Stop;
                        if let Some(term) = term {
                            let typed = self.dictating.typed;
                            let mut sent = false;
                            let mut kept = 0;
                            term.update(cx, |p, _| match order {
                                Order::Send | Order::Stop => {
                                    if text.contains('\n') {
                                        p.term.paste_text(&text);
                                    } else {
                                        p.term.type_text(&text);
                                    }
                                    // Lines kept by "nouvelle ligne" are sent too.
                                    sent = !text.is_empty() || typed > 0;
                                }
                                // Pasted: typed, the line break would send the message.
                                Order::Newline => {
                                    p.term.paste_text(&format!("{text}\n"));
                                    kept = typed + text.chars().count() + 1;
                                }
                                Order::Cancel => p.term.type_text(&"\x7f".repeat(typed)),
                                Order::Escape => p.term.type_text("\x1b"),
                            });
                            if sent {
                                self.dictating.enter = Some((pane, Instant::now()));
                            }
                            self.dictating.typed = if order == Order::Newline { kept } else { 0 };
                        }
                    }
                    Outcome::Nothing => {}
                    Outcome::Failed(e) => {
                        again = false;
                        self.errors.push(match e {
                            voice::Error::Denied => if cfg!(windows) {
                                t.voice_denied_windows
                            } else {
                                t.voice_denied
                            }
                            .to_owned(),
                            voice::Error::Unavailable => t.voice_unavailable.to_owned(),
                            voice::Error::Online => t.voice_online.to_owned(),
                            voice::Error::Other(e) => t.voice_failed.replace("{e}", &e),
                        });
                    }
                }
                if again {
                    self.start_dictation(pane);
                } else {
                    self.dictating.typed = 0;
                }
                cx.notify();
            }
        }
        if let Some((pane, at)) = self.dictating.enter {
            if at.elapsed() >= Duration::from_millis(150) {
                self.dictating.enter = None;
                if let Some(term) = self.pane_entity(pane) {
                    term.update(cx, |p, _| p.term.type_text("\r"));
                }
            } else {
                self.waker.request_repaint_after(Duration::from_millis(30));
            }
        }
    }

    /// The microphone of the bar of pane `id`, where Claude Code runs: listening, a red disc swelling
    /// with the voice and what was heard so far beside it.
    pub(super) fn mic_button(&self, id: PaneId, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let red = crate::ui::colors::danger();
        let listening = self
            .dictating
            .now
            .as_ref()
            .filter(|(p, _)| *p == id)
            .map(|(_, d)| (d.level(), d.text()));
        let tip: SharedString = match &listening {
            Some(_) => t.mic_listening.into(),
            None => t
                .mic_tip
                .replace("{key}", &self.config.settings.shortcuts.dictate.label())
                .into(),
        };
        let button = div()
            .id(("b-mic", id as usize))
            .size(px(26.))
            .flex_none()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .tooltip(super::tree::tooltip(tip))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.mic_click(id, cx);
            }));
        match listening {
            Some((level, heard)) => {
                let heard = if heard.is_empty() {
                    t.mic_speak.to_owned()
                } else {
                    heard
                };
                let disc = 18. + level * 8.;
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .max_w(px(320.))
                            .text_size(px(12.))
                            .text_color(red)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(heard),
                    )
                    .child(
                        button
                            .relative()
                            .child(
                                div()
                                    .absolute()
                                    .size(px(disc))
                                    .rounded_full()
                                    .bg(with_alpha_hsla(red, 0.25 + level * 0.35)),
                            )
                            .child(crate::ui::icons::icon("mic", 14., red)),
                    )
                    .into_any_element()
            }
            None => button
                .hover(|s| s.bg(g.hover))
                .child(crate::ui::icons::icon("mic", 14., g.muted))
                .into_any_element(),
        }
    }
}

impl Shell {
    pub(super) fn on_key_up(&mut self, ev: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dictation_key_up(ev, cx);
    }
}
