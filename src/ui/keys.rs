//! The keyboard under GPUI: keys turned into what terminal programs read, and the shortcuts of the
//! settings (see `config::Shortcut`) matched against the keys pressed.

use alacritty_terminal::term::TermMode;
use gpui::{Keystroke, Modifiers};

use crate::config::Shortcut;

/// xterm modifier parameter (1 + shift + 2*alt + 4*ctrl), or `None` when no modifier is held.
fn modifier_param(m: &Modifiers) -> Option<u8> {
    let v = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.control as u8;
    (v > 1).then_some(v)
}

/// `CSI 1 ; mod X` when modified, otherwise `CSI X` (or `SS3 X` in application cursor mode).
fn cursor_key(letter: char, m: &Modifiers, mode: TermMode) -> Vec<u8> {
    match modifier_param(m) {
        Some(p) => format!("\x1b[1;{p}{letter}").into_bytes(),
        None if mode.contains(TermMode::APP_CURSOR) => format!("\x1bO{letter}").into_bytes(),
        None => format!("\x1b[{letter}").into_bytes(),
    }
}

/// `CSI n ~` style keys (PageUp, Delete, F5...).
fn tilde_key(n: u8, m: &Modifiers) -> Vec<u8> {
    match modifier_param(m) {
        Some(p) => format!("\x1b[{n};{p}~").into_bytes(),
        None => format!("\x1b[{n}~").into_bytes(),
    }
}

fn ss3_key(letter: char, m: &Modifiers) -> Vec<u8> {
    match modifier_param(m) {
        Some(p) => format!("\x1b[1;{p}{letter}").into_bytes(),
        None => format!("\x1bO{letter}").into_bytes(),
    }
}

/// The bytes a key press sends to the program, for the keys that aren't text: Enter, arrows,
/// function keys, Ctrl+letter… Text (letters, accents, what the input method composes) is left to
/// the input method, which hands it over once composed.
pub fn key_to_bytes(k: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let m = &k.modifiers;
    let mac = cfg!(target_os = "macos");
    // On macOS, Cmd is reserved for application shortcuts, except the usual line editing ones:
    // Cmd+← / Cmd+→ start / end of line, Cmd+⌫ erases the line (as Ctrl+A, Ctrl+E, Ctrl+U).
    if m.platform {
        return match k.key.as_str() {
            "left" if mac => Some(b"\x01".to_vec()),
            "right" if mac => Some(b"\x05".to_vec()),
            "backspace" if mac => Some(b"\x15".to_vec()),
            _ => None,
        };
    }
    let bytes = match k.key.as_str() {
        "enter" => {
            if m.alt {
                b"\x1b\r".to_vec()
            } else {
                b"\r".to_vec()
            }
        }
        "backspace" => {
            if m.control {
                b"\x08".to_vec()
            } else if m.alt {
                b"\x1b\x7f".to_vec()
            } else {
                b"\x7f".to_vec()
            }
        }
        "tab" => {
            if m.shift {
                b"\x1b[Z".to_vec()
            } else {
                b"\t".to_vec()
            }
        }
        "escape" => b"\x1b".to_vec(),
        "up" => cursor_key('A', m, mode),
        "down" => cursor_key('B', m, mode),
        "right" => cursor_key('C', m, mode),
        "left" => cursor_key('D', m, mode),
        "home" => cursor_key('H', m, mode),
        "end" => cursor_key('F', m, mode),
        "insert" => tilde_key(2, m),
        "delete" => tilde_key(3, m),
        "pageup" => tilde_key(5, m),
        "pagedown" => tilde_key(6, m),
        "f1" => ss3_key('P', m),
        "f2" => ss3_key('Q', m),
        "f3" => ss3_key('R', m),
        "f4" => ss3_key('S', m),
        "f5" => tilde_key(15, m),
        "f6" => tilde_key(17, m),
        "f7" => tilde_key(18, m),
        "f8" => tilde_key(19, m),
        "f9" => tilde_key(20, m),
        "f10" => tilde_key(21, m),
        "f11" => tilde_key(23, m),
        "f12" => tilde_key(24, m),
        "space" if m.control => vec![0x00],
        _ if m.control => return ctrl_key(k),
        // Alt as Meta (on macOS, Option composes characters instead: needed for | { } [ ] on AZERTY).
        key if m.alt && !mac => {
            let mut chars = key.chars();
            let c = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            let c = if m.shift { c.to_ascii_uppercase() } else { c };
            let mut out = vec![0x1b];
            out.extend(c.to_string().as_bytes());
            out
        }
        _ => return None,
    };
    Some(bytes)
}

/// Ctrl+letter and the few punctuation control codes.
fn ctrl_key(k: &Keystroke) -> Option<Vec<u8>> {
    let code = match k.key.as_str() {
        "space" | "2" | "@" => 0x00,
        "[" | "3" => 0x1b,
        "\\" | "4" => 0x1c,
        "]" | "5" => 0x1d,
        "6" | "^" => 0x1e,
        "-" | "/" | "7" | "_" => 0x1f,
        key => {
            let mut chars = key.chars();
            let c = chars.next()?.to_ascii_lowercase();
            if chars.next().is_some() || !c.is_ascii_lowercase() {
                return None;
            }
            c as u8 - b'a' + 1
        }
    };
    let mut out = Vec::with_capacity(2);
    if k.modifiers.alt {
        out.push(0x1b);
    }
    out.push(code);
    Some(out)
}

/// A key's name as the settings write it ("K", "Plus", "Up"…), as GPUI names it ("k", "+", "up").
pub(crate) fn gpui_key(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "arrowup" | "⏶" => "up",
        "arrowdown" | "⏷" => "down",
        "arrowleft" | "⏴" => "left",
        "arrowright" | "⏵" => "right",
        "return" | "numpadenter" => "enter",
        "esc" => "escape",
        "plus" | "numpadadd" => "+",
        "minus" | "numpadsubtract" | "−" => "-",
        "equals" | "equal" | "numpadequal" => "=",
        "comma" | "numpadcomma" => ",",
        "period" | "numpaddecimal" => ".",
        "semicolon" => ";",
        "colon" => ":",
        "slash" | "numpaddivide" => "/",
        "backslash" => "\\",
        "openbracket" | "bracketleft" => "[",
        "closebracket" | "bracketright" => "]",
        "backtick" | "backquote" | "grave" => "`",
        "quote" => "'",
        "pipe" => "|",
        "questionmark" => "?",
        "exclamationmark" => "!",
        " " => "space",
        other => return other.strip_prefix("num").filter(|d| d.len() == 1 && d.chars().all(|c| c.is_ascii_digit())).unwrap_or(other).to_owned(),
    }
    .to_owned()
}

/// Whether the key pressed is `shortcut`. "+" also matches "=" (the same key without Shift on most
/// layouts), as egui did.
pub fn matches(shortcut: &Shortcut, k: &Keystroke) -> bool {
    let Some(chord) = shortcut.chord() else { return false };
    let m = &k.modifiers;
    if chord.cmd != m.platform || chord.ctrl != m.control || chord.alt != m.alt {
        return false;
    }
    let want = gpui_key(&chord.key);
    let pressed = k.key.to_ascii_lowercase();
    if want == "+" {
        // ⌘ + is typed ⌘ = on most layouts (Shift or not), or "+" itself.
        return pressed == "+" || pressed == "=" || k.key_char.as_deref() == Some("+");
    }
    chord.shift == m.shift && (pressed == want || k.key_char.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(&want)))
}

/// The key pressed, as the settings write it (to record a new shortcut): `None` for a modifier alone.
pub fn typed(k: &Keystroke) -> Option<Shortcut> {
    let m = &k.modifiers;
    let key = match k.key.as_str() {
        "shift" | "control" | "alt" | "platform" | "function" | "" => return None,
        "up" => "Up".to_owned(),
        "down" => "Down".to_owned(),
        "left" => "Left".to_owned(),
        "right" => "Right".to_owned(),
        "+" => "Plus".to_owned(),
        "-" => "Minus".to_owned(),
        "=" => "Equals".to_owned(),
        "," => "Comma".to_owned(),
        "." => "Period".to_owned(),
        "enter" => "Enter".to_owned(),
        "escape" => "Escape".to_owned(),
        "space" => "Space".to_owned(),
        "tab" => "Tab".to_owned(),
        "backspace" => "Backspace".to_owned(),
        "delete" => "Delete".to_owned(),
        "pageup" => "PageUp".to_owned(),
        "pagedown" => "PageDown".to_owned(),
        "home" => "Home".to_owned(),
        "end" => "End".to_owned(),
        key if key.len() > 1 && key.starts_with('f') => key.to_ascii_uppercase(),
        key => key.to_ascii_uppercase(),
    };
    Some(Shortcut::typed(m.platform, m.control, m.alt, m.shift, &key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ks(text: &str) -> Keystroke {
        Keystroke::parse(text).unwrap()
    }

    #[test]
    fn keys_to_bytes() {
        let mode = TermMode::empty();
        assert_eq!(key_to_bytes(&ks("enter"), mode).unwrap(), b"\r");
        assert_eq!(key_to_bytes(&ks("ctrl-c"), mode).unwrap(), b"\x03");
        assert_eq!(key_to_bytes(&ks("up"), mode).unwrap(), b"\x1b[A");
        assert_eq!(key_to_bytes(&ks("up"), TermMode::APP_CURSOR).unwrap(), b"\x1bOA");
        assert_eq!(key_to_bytes(&ks("shift-up"), mode).unwrap(), b"\x1b[1;2A");
        assert_eq!(key_to_bytes(&ks("shift-tab"), mode).unwrap(), b"\x1b[Z");
        assert_eq!(key_to_bytes(&ks("f5"), mode).unwrap(), b"\x1b[15~");
        assert!(key_to_bytes(&ks("a"), mode).is_none());
    }

    #[test]
    fn shortcuts_match() {
        assert!(matches(&Shortcut("Cmd+Shift+T".into()), &ks("cmd-shift-t")));
        assert!(!matches(&Shortcut("Cmd+T".into()), &ks("cmd-shift-t")));
        assert!(matches(&Shortcut("Cmd+Plus".into()), &ks("cmd-=")));
        assert!(matches(&Shortcut("Ctrl+Alt+F2".into()), &ks("ctrl-alt-f2")));
        assert!(matches(&Shortcut("Cmd+Shift+Enter".into()), &ks("cmd-shift-enter")));
        assert_eq!(typed(&ks("ctrl-alt-f2")).unwrap().0, "Ctrl+Alt+F2");
        assert_eq!(typed(&ks("cmd-shift-k")).unwrap().0, "Cmd+Shift+K");
    }
}
