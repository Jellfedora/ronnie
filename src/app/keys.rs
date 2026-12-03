//! The shortcuts of the settings (see `config::Shortcut`) as egui reads the keyboard.

use egui::{Key, KeyboardShortcut, Modifiers};

use crate::config::{Shortcut, ZoomWheel};

pub(super) trait ShortcutExt {
    /// The shortcut as egui matches it; `None` for a key egui doesn't know.
    fn parse(&self) -> Option<KeyboardShortcut>;
}

impl ShortcutExt for Shortcut {
    fn parse(&self) -> Option<KeyboardShortcut> {
        let chord = self.chord()?;
        let key = Key::from_name(&chord.key)?;
        let mut modifiers = Modifiers {
            alt: chord.alt,
            ctrl: chord.ctrl,
            shift: chord.shift,
            mac_cmd: chord.cmd,
            command: false,
        };
        modifiers.command = chord.command();
        Some(KeyboardShortcut::new(modifiers, key))
    }
}

/// The shortcut `modifiers` + `key` just typed.
pub(super) fn typed(modifiers: Modifiers, key: Key) -> Shortcut {
    Shortcut::typed(modifiers.mac_cmd, modifiers.ctrl, modifiers.alt, modifiers.shift, key.name())
}

/// Whether `wheel`'s modifier is held alone.
pub(super) fn wheel_held(wheel: ZoomWheel, m: Modifiers) -> bool {
    wheel.held(m.command, m.ctrl, m.alt, m.shift)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_shortcuts() {
        let k = Shortcut("Cmd+Shift+K".into()).parse().unwrap();
        assert!(k.modifiers.mac_cmd && k.modifiers.shift && !k.modifiers.ctrl);
        assert_eq!(k.logical_key, Key::K);
        let t = typed(
            Modifiers {
                ctrl: true,
                alt: true,
                ..Default::default()
            },
            Key::F2,
        );
        assert_eq!(t.0, "Ctrl+Alt+F2");
        assert_eq!(t.parse().unwrap().logical_key, Key::F2);
        assert!(Shortcut("Hyper+K".into()).parse().is_none());
        assert_eq!(Shortcut("Cmd++".into()).parse().unwrap().logical_key, Key::Plus);
        assert_eq!(
            Shortcut("Cmd+Shift+Up".into()).label(),
            if cfg!(target_os = "macos") { "⇧ ⌘ ⏶" } else { "Cmd+Shift+Up" }
        );
    }
}
