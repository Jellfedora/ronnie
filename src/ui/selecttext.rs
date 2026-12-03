//! Text that can be selected with the mouse and copied (⌘ C, or the right click copies what is picked),
//! as egui's selectable labels: the comments of issues and pull requests. Double click: a word; triple
//! click: everything.

use std::ops::Range;

use gpui::{
    ClipboardItem, Context, FocusHandle, HighlightStyle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, SharedString, StyledText, TextLayout, Window, div, prelude::*,
};

use crate::ui::Look;

pub struct SelectText {
    text: SharedString,
    focus: FocusHandle,
    /// From `anchor` to `head`, in bytes.
    anchor: usize,
    head: usize,
    selecting: bool,
    layout: Option<TextLayout>,
}

impl SelectText {
    pub fn new(text: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self { text: text.into(), focus: cx.focus_handle(), anchor: 0, head: 0, selecting: false, layout: None }
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    /// The byte under `p`, at a character's edge.
    fn index_at(&self, p: gpui::Point<gpui::Pixels>) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let i = layout.index_for_position(p).unwrap_or_else(|i| i).min(self.text.len());
        Some(edge(&self.text, i))
    }

    fn copy(&self, cx: &mut Context<Self>) {
        let sel = self.selection();
        if !sel.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text[sel].to_owned()));
        }
    }

    fn on_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        let Some(at) = self.index_at(ev.position) else { return };
        match ev.click_count {
            1 if ev.modifiers.shift => self.head = at,
            1 => {
                (self.anchor, self.head) = (at, at);
                self.selecting = true;
            }
            2 => (self.anchor, self.head) = word(&self.text, at),
            _ => (self.anchor, self.head) = (0, self.text.len()),
        }
        cx.notify();
    }

    fn on_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && ev.pressed_button == Some(MouseButton::Left) {
            if let Some(at) = self.index_at(ev.position) {
                self.head = at;
                cx.notify();
            }
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let m = &ev.keystroke.modifiers;
        let command = if cfg!(target_os = "macos") { m.platform } else { m.control };
        match ev.keystroke.key.as_str() {
            "c" if command => self.copy(cx),
            "a" if command => {
                (self.anchor, self.head) = (0, self.text.len());
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

/// `i` moved back to a character's edge.
fn edge(text: &str, mut i: usize) -> usize {
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// The word around byte `at` (letters, digits and _), else the character there.
fn word(text: &str, at: usize) -> (usize, usize) {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    // On a space or a sign: that character alone.
    if let Some(c) = text[at..].chars().next().filter(|c| !is_word(*c)) {
        return (at, at + c.len_utf8());
    }
    let start = text[..at].char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map_or(at, |(i, _)| i);
    let end = text[at..].char_indices().find(|(_, c)| !is_word(*c)).map_or(text.len(), |(i, _)| at + i);
    (start, end)
}

impl Render for SelectText {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = cx.global::<Look>().glass.accent;
        let sel = self.selection();
        let focused = self.focus.is_focused(window);
        let mut styled = StyledText::new(self.text.clone());
        if !sel.is_empty() {
            let bg = gpui::Hsla { a: if focused { 0.35 } else { 0.18 }, ..accent };
            styled = styled.with_highlights(vec![(sel, HighlightStyle { background_color: Some(bg), ..Default::default() })]);
        }
        self.layout = Some(styled.layout().clone());
        div()
            .id("select-text")
            .track_focus(&self.focus)
            .cursor(gpui::CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
            .on_mouse_move(cx.listener(Self::on_move))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.selecting = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.selecting = false))
            // The right click copies what is picked.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.copy(cx);
                    cx.stop_propagation();
                }),
            )
            .child(styled)
    }
}

#[cfg(test)]
mod tests {
    use super::{edge, word};

    #[test]
    fn words_and_edges() {
        let s = "salut l'équipe_2, ça va";
        assert_eq!(word(s, 2), (0, 5));
        let e = s.find('é').unwrap();
        assert_eq!(&s[word(s, e + 2).0..word(s, e + 2).1], "équipe_2");
        // On a comma: the comma alone.
        let c = s.find(',').unwrap();
        assert_eq!(word(s, c), (c, c + 1));
        assert_eq!(edge(s, e + 1), e);
    }
}
