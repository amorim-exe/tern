//! Mouse reporting: turn clicks, drags and wheel into the escape sequences that
//! full-screen apps (htop, vim, tmux, less...) ask for with DECSET 1000/1002/1003.
use alacritty_terminal::term::TermMode;
use winit::keyboard::ModifiersState;

pub const LEFT: u8 = 0;
pub const MIDDLE: u8 = 1;
pub const RIGHT: u8 = 2;
/// Motion with no button held (any-event tracking).
pub const NONE: u8 = 3;
pub const WHEEL_UP: u8 = 64;
pub const WHEEL_DOWN: u8 = 65;

/// Modifier bits of the xterm button code.
pub fn mods(m: ModifiersState) -> u8 {
    4 * m.shift_key() as u8 + 8 * m.alt_key() as u8 + 16 * m.control_key() as u8
}

/// Does the app want this event? Clicks need 1000+, drags 1002+, bare motion 1003.
pub fn wants(mode: TermMode, button: u8, motion: bool) -> bool {
    match (motion, button) {
        (false, _) => mode.intersects(TermMode::MOUSE_MODE),
        (true, NONE) => mode.contains(TermMode::MOUSE_MOTION),
        (true, _) => mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION),
    }
}

/// Encode one event at 0-based cell (col, row). SGR (1006) when the app asked for it,
/// else UTF-8 (1005) or the classic X10 bytes. None if the position can't be encoded.
pub fn encode(button: u8, pressed: bool, motion: bool, mods: u8, col: usize, row: usize, mode: TermMode) -> Option<Vec<u8>> {
    let motion_bit = if motion { 32 } else { 0 };
    if mode.contains(TermMode::SGR_MOUSE) {
        let code = button + mods + motion_bit;
        let end = if pressed { 'M' } else { 'm' };
        return Some(format!("\x1b[<{code};{};{}{end}", col + 1, row + 1).into_bytes());
    }
    // Legacy encodings can't say which button was released.
    let code = if pressed { button } else { NONE } + mods + motion_bit;
    let utf8 = mode.contains(TermMode::UTF8_MOUSE);
    let mut out = b"\x1b[M".to_vec();
    for v in [code as usize, col + 1, row + 1] {
        let n = v + 32;
        if utf8 {
            if n >= 0x800 {
                return None;
            }
            let mut buf = [0; 4];
            out.extend_from_slice(char::from_u32(n as u32)?.encode_utf8(&mut buf).as_bytes());
        } else {
            out.push(u8::try_from(n).ok()?);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sgr() {
        let m = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
        assert_eq!(encode(LEFT, true, false, 0, 0, 0, m).unwrap(), b"\x1b[<0;1;1M");
        assert_eq!(encode(LEFT, false, false, 0, 9, 4, m).unwrap(), b"\x1b[<0;10;5m");
        assert_eq!(encode(LEFT, true, true, 16, 299, 99, m).unwrap(), b"\x1b[<48;300;100M");
        assert_eq!(encode(WHEEL_DOWN, true, false, 0, 1, 1, m).unwrap(), b"\x1b[<65;2;2M");
    }

    #[test]
    fn x10_and_utf8() {
        let m = TermMode::MOUSE_REPORT_CLICK;
        assert_eq!(encode(RIGHT, true, false, 0, 0, 0, m).unwrap(), b"\x1b[M\x22\x21\x21");
        assert_eq!(encode(RIGHT, false, false, 0, 0, 0, m).unwrap(), b"\x1b[M\x23\x21\x21");
        assert_eq!(encode(LEFT, true, false, 0, 300, 0, m), None);
        let u = m | TermMode::UTF8_MOUSE;
        assert_eq!(encode(LEFT, true, false, 0, 300, 0, u).unwrap(), "\x1b[M\u{20}\u{14d}\u{21}".as_bytes());
    }

    #[test]
    fn tracking_levels() {
        assert!(!wants(TermMode::empty(), LEFT, false));
        assert!(wants(TermMode::MOUSE_REPORT_CLICK, LEFT, false));
        assert!(!wants(TermMode::MOUSE_REPORT_CLICK, LEFT, true));
        assert!(wants(TermMode::MOUSE_DRAG, LEFT, true));
        assert!(!wants(TermMode::MOUSE_DRAG, NONE, true));
        assert!(wants(TermMode::MOUSE_MOTION, NONE, true));
    }
}
