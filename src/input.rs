use alacritty_terminal::term::TermMode;
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

/// Canonical name of a key press, e.g. "ctrl+shift+t", used to look up keybinds.
pub fn chord_name(event: &KeyEvent, mods: ModifiersState) -> Option<String> {
    let key = match event.key_without_modifiers() {
        Key::Character(s) => s.to_lowercase(),
        Key::Named(n) => match n {
            NamedKey::Tab => "tab".into(),
            NamedKey::Enter => "enter".into(),
            NamedKey::Space => "space".into(),
            NamedKey::Backspace => "backspace".into(),
            NamedKey::Escape => "escape".into(),
            NamedKey::Delete => "delete".into(),
            NamedKey::Insert => "insert".into(),
            NamedKey::Home => "home".into(),
            NamedKey::End => "end".into(),
            NamedKey::PageUp => "pageup".into(),
            NamedKey::PageDown => "pagedown".into(),
            NamedKey::ArrowUp => "up".into(),
            NamedKey::ArrowDown => "down".into(),
            NamedKey::ArrowLeft => "left".into(),
            NamedKey::ArrowRight => "right".into(),
            NamedKey::F1 => "f1".into(),
            NamedKey::F2 => "f2".into(),
            NamedKey::F3 => "f3".into(),
            NamedKey::F4 => "f4".into(),
            NamedKey::F5 => "f5".into(),
            NamedKey::F6 => "f6".into(),
            NamedKey::F7 => "f7".into(),
            NamedKey::F8 => "f8".into(),
            NamedKey::F9 => "f9".into(),
            NamedKey::F10 => "f10".into(),
            NamedKey::F11 => "f11".into(),
            NamedKey::F12 => "f12".into(),
            _ => return None,
        },
        _ => return None,
    };
    let mut s = String::new();
    if mods.control_key() {
        s.push_str("ctrl+");
    }
    if mods.alt_key() {
        s.push_str("alt+");
    }
    if mods.shift_key() {
        s.push_str("shift+");
    }
    if mods.super_key() {
        s.push_str("super+");
    }
    s.push_str(&key);
    Some(s)
}

/// Normalize a user-written chord ("Shift+Ctrl+T") to chord_name's format.
pub fn normalize_chord(s: &str) -> String {
    let parts: Vec<String> = s.split('+').map(|p| p.trim().to_lowercase()).collect();
    let (mods, key) = match parts.split_last() {
        Some((k, m)) if !k.is_empty() => (m, k.clone()),
        // "ctrl++" style
        _ => (&parts[..parts.len().saturating_sub(2)], "+".to_string()),
    };
    let has = |n: &str| mods.iter().any(|m| m == n || (n == "ctrl" && m == "control"));
    let mut out = String::new();
    for m in ["ctrl", "alt", "shift", "super"] {
        if has(m) {
            out.push_str(m);
            out.push('+');
        }
    }
    out.push_str(&key);
    out
}

fn csi_mod(mods: ModifiersState) -> u8 {
    1 + mods.shift_key() as u8 + 2 * mods.alt_key() as u8 + 4 * mods.control_key() as u8
}

/// Encode a key press into the bytes a shell expects (xterm style).
pub fn encode(event: &KeyEvent, mods: ModifiersState, mode: TermMode) -> Option<Vec<u8>> {
    let m = csi_mod(mods);
    let app_cursor = mode.contains(TermMode::APP_CURSOR);
    let cursor_key = |c: char| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[1;{m}{c}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{c}").into_bytes()
        } else {
            format!("\x1b[{c}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if m > 1 { format!("\x1b[{n};{m}~").into_bytes() } else { format!("\x1b[{n}~").into_bytes() }
    };
    let alt_prefix = |mut v: Vec<u8>| -> Vec<u8> {
        if mods.alt_key() {
            v.insert(0, 0x1b);
        }
        v
    };

    if let Key::Named(named) = &event.logical_key {
        let bytes = match named {
            NamedKey::Enter => alt_prefix(b"\r".to_vec()),
            NamedKey::Backspace => alt_prefix(if mods.control_key() { vec![0x08] } else { vec![0x7f] }),
            NamedKey::Tab => {
                if mods.shift_key() { b"\x1b[Z".to_vec() } else { alt_prefix(b"\t".to_vec()) }
            }
            NamedKey::Escape => alt_prefix(vec![0x1b]),
            NamedKey::Space => alt_prefix(if mods.control_key() { vec![0] } else { b" ".to_vec() }),
            NamedKey::ArrowUp => cursor_key('A'),
            NamedKey::ArrowDown => cursor_key('B'),
            NamedKey::ArrowRight => cursor_key('C'),
            NamedKey::ArrowLeft => cursor_key('D'),
            NamedKey::Home => cursor_key('H'),
            NamedKey::End => cursor_key('F'),
            NamedKey::Insert => tilde(2),
            NamedKey::Delete => tilde(3),
            NamedKey::PageUp => tilde(5),
            NamedKey::PageDown => tilde(6),
            NamedKey::F1 => b"\x1bOP".to_vec(),
            NamedKey::F2 => b"\x1bOQ".to_vec(),
            NamedKey::F3 => b"\x1bOR".to_vec(),
            NamedKey::F4 => b"\x1bOS".to_vec(),
            NamedKey::F5 => tilde(15),
            NamedKey::F6 => tilde(17),
            NamedKey::F7 => tilde(18),
            NamedKey::F8 => tilde(19),
            NamedKey::F9 => tilde(20),
            NamedKey::F10 => tilde(21),
            NamedKey::F11 => tilde(23),
            NamedKey::F12 => tilde(24),
            _ => return None,
        };
        return Some(bytes);
    }

    // Ctrl+<char> -> control code.
    if mods.control_key() && !mods.alt_key() {
        if let Key::Character(s) = event.key_without_modifiers() {
            let mut chars = s.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                let code = match c.to_ascii_lowercase() {
                    c @ 'a'..='z' => Some(c as u8 & 0x1f),
                    '[' => Some(0x1b),
                    '\\' => Some(0x1c),
                    ']' => Some(0x1d),
                    '6' | '^' => Some(0x1e),
                    '-' | '_' => Some(0x1f),
                    '2' | '@' | ' ' => Some(0),
                    _ => None,
                };
                if let Some(code) = code {
                    return Some(vec![code]);
                }
            }
        }
    }

    let text = event.text.as_ref()?;
    if text.is_empty() {
        return None;
    }
    // On Windows AltGr arrives as Ctrl+Alt: send the composed text as-is.
    if mods.control_key() && mods.alt_key() {
        return Some(text.as_bytes().to_vec());
    }
    Some(alt_prefix(text.as_bytes().to_vec()))
}
