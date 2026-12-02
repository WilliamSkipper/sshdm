use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use vt100::MouseProtocolMode;

/// Convert a crossterm `KeyEvent` into raw ANSI/VT bytes for a child PTY.
pub fn key_event_to_bytes(event: KeyEvent, app_cursor: bool) -> Vec<u8> {
    let mods = event.modifiers;
    let has_alt = mods.contains(KeyModifiers::ALT);
    let has_ctrl = mods.contains(KeyModifiers::CONTROL);
    let has_shift = mods.contains(KeyModifiers::SHIFT);

    if has_ctrl
        && !has_alt
        && let Some(ctrl_bytes) = encode_ctrl_key(event.code)
    {
        return ctrl_bytes;
    }

    let mod_param = xterm_modifier_param(mods);

    match event.code {
        KeyCode::Char(c) => {
            let mut out = Vec::with_capacity(5);
            if has_alt {
                out.push(0x1b);
            }
            let mut buf = [0u8; 4];
            let s = c.encode_utf8(&mut buf);
            out.extend_from_slice(s.as_bytes());
            out
        }
        KeyCode::Enter => {
            if has_alt {
                vec![0x1b, b'\r']
            } else {
                vec![b'\r']
            }
        }
        KeyCode::Backspace => {
            if has_alt {
                vec![0x1b, 0x7f]
            } else {
                vec![0x7f]
            }
        }
        KeyCode::Tab => {
            if has_shift {
                b"\x1b[Z".to_vec()
            } else if has_alt {
                b"\x1b\t".to_vec()
            } else {
                b"\t".to_vec()
            }
        }
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Esc => vec![0x1b],
        KeyCode::Up => encode_arrow(b'A', mod_param, app_cursor),
        KeyCode::Down => encode_arrow(b'B', mod_param, app_cursor),
        KeyCode::Right => encode_arrow(b'C', mod_param, app_cursor),
        KeyCode::Left => encode_arrow(b'D', mod_param, app_cursor),
        KeyCode::Home => {
            if mod_param > 1 {
                format!("\x1b[1;{mod_param}H").into_bytes()
            } else if app_cursor {
                b"\x1bOH".to_vec()
            } else {
                b"\x1b[H".to_vec()
            }
        }
        KeyCode::End => {
            if mod_param > 1 {
                format!("\x1b[1;{mod_param}F").into_bytes()
            } else if app_cursor {
                b"\x1bOF".to_vec()
            } else {
                b"\x1b[F".to_vec()
            }
        }
        KeyCode::Insert => encode_tilde(2, mod_param),
        KeyCode::Delete => encode_tilde(3, mod_param),
        KeyCode::PageUp => encode_tilde(5, mod_param),
        KeyCode::PageDown => encode_tilde(6, mod_param),
        KeyCode::F(n) => encode_function_key(n, mod_param),
        _ => Vec::new(),
    }
}

fn encode_ctrl_key(code: KeyCode) -> Option<Vec<u8>> {
    match code {
        KeyCode::Char(' ') | KeyCode::Char('@') => Some(vec![0x00]),
        KeyCode::Char('[') => Some(vec![0x1b]),
        KeyCode::Char('\\') => Some(vec![0x1c]),
        KeyCode::Char(']') => Some(vec![0x1d]),
        KeyCode::Char('^') => Some(vec![0x1e]),
        KeyCode::Char('_') => Some(vec![0x1f]),
        KeyCode::Char(c) if c.is_ascii_alphabetic() => {
            let b = (c.to_ascii_lowercase() as u8) - b'a' + 1;
            Some(vec![b])
        }
        _ => None,
    }
}

fn xterm_modifier_param(mods: KeyModifiers) -> u8 {
    let mut code = 1u8;
    if mods.contains(KeyModifiers::SHIFT) {
        code += 1;
    }
    if mods.contains(KeyModifiers::ALT) {
        code += 2;
    }
    if mods.contains(KeyModifiers::CONTROL) {
        code += 4;
    }
    code
}

fn encode_arrow(dir: u8, mod_param: u8, app_cursor: bool) -> Vec<u8> {
    if mod_param > 1 {
        format!("\x1b[1;{mod_param}{}", dir as char).into_bytes()
    } else if app_cursor {
        vec![0x1b, b'O', dir]
    } else {
        vec![0x1b, b'[', dir]
    }
}

fn encode_tilde(num: u8, mod_param: u8) -> Vec<u8> {
    if mod_param > 1 {
        format!("\x1b[{num};{mod_param}~").into_bytes()
    } else {
        format!("\x1b[{num}~").into_bytes()
    }
}

fn encode_function_key(n: u8, mod_param: u8) -> Vec<u8> {
    match n {
        1..=4 => {
            let suffix = (b'P' + (n - 1)) as char;
            if mod_param > 1 {
                format!("\x1b[1;{mod_param}{suffix}").into_bytes()
            } else {
                format!("\x1bO{suffix}").into_bytes()
            }
        }
        5 => encode_tilde(15, mod_param),
        6 => encode_tilde(17, mod_param),
        7 => encode_tilde(18, mod_param),
        8 => encode_tilde(19, mod_param),
        9 => encode_tilde(20, mod_param),
        10 => encode_tilde(21, mod_param),
        11 => encode_tilde(23, mod_param),
        12 => encode_tilde(24, mod_param),
        _ => Vec::new(),
    }
}

/// Convert a window-relative mouse event into SGR mouse escape sequence when enabled.
pub fn mouse_event_to_sgr_bytes(
    mouse: MouseEvent,
    rel_col: u16,
    rel_row: u16,
    mode: MouseProtocolMode,
) -> Option<Vec<u8>> {
    if matches!(mode, MouseProtocolMode::None) {
        return None;
    }

    let x = rel_col.saturating_add(1);
    let y = rel_row.saturating_add(1);
    let mut mod_bits = 0u8;
    if mouse.modifiers.contains(KeyModifiers::SHIFT) {
        mod_bits |= 4;
    }
    if mouse.modifiers.contains(KeyModifiers::ALT) {
        mod_bits |= 8;
    }
    if mouse.modifiers.contains(KeyModifiers::CONTROL) {
        mod_bits |= 16;
    }

    let (btn, suffix) = match mouse.kind {
        MouseEventKind::Down(b) => (button_code(b), 'M'),
        MouseEventKind::Up(b) => (button_code(b), 'm'),
        MouseEventKind::Drag(b) => (button_code(b) + 32, 'M'),
        MouseEventKind::Moved => {
            if !matches!(mode, MouseProtocolMode::AnyMotion) {
                return None;
            }
            (35, 'M')
        }
        MouseEventKind::ScrollUp => (64, 'M'),
        MouseEventKind::ScrollDown => (65, 'M'),
        MouseEventKind::ScrollLeft => (66, 'M'),
        MouseEventKind::ScrollRight => (67, 'M'),
    };

    Some(format!("\x1b[{};{};{}{}", btn | mod_bits, x, y, suffix).into_bytes())
}

fn button_code(btn: MouseButton) -> u8 {
    match btn {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_ctrl_and_alt_and_arrows() {
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(key_event_to_bytes(ctrl_c, false), vec![0x03]);

        let alt_x = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT);
        assert_eq!(key_event_to_bytes(alt_x, false), b"\x1bx".to_vec());

        let up_norm = KeyEvent::new(KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(key_event_to_bytes(up_norm, false), b"\x1b[A".to_vec());
        assert_eq!(key_event_to_bytes(up_norm, true), b"\x1bOA".to_vec());

        let f5 = KeyEvent::new(KeyCode::F(5), KeyModifiers::NONE);
        assert_eq!(key_event_to_bytes(f5, false), b"\x1b[15~".to_vec());
    }

    #[test]
    fn encodes_sgr_mouse_events() {
        let down = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 10,
            row: 5,
            modifiers: KeyModifiers::NONE,
        };
        let bytes = mouse_event_to_sgr_bytes(down, 3, 2, MouseProtocolMode::PressRelease)
            .expect("sgr bytes");
        assert_eq!(bytes, b"\x1b[0;4;3M".to_vec());
    }
}
