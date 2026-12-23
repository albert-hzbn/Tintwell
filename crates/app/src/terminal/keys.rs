//! What programs in the terminal get for each key.

use gpui::Keystroke;

/// What xterm sends for keys that do not simply type text.
pub(super) fn key_bytes(key: &Keystroke, app_cursor: bool) -> Option<Vec<u8>> {
    let m = key.modifiers;
    if m.platform {
        return None;
    }
    let modifier = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.control as u8;
    let plain = modifier == 1;
    let letter = |c: char| {
        let start = if app_cursor && plain { "\x1bO" } else { "\x1b[" };
        if plain { format!("{start}{c}") } else { format!("\x1b[1;{modifier}{c}") }
    };
    let number = |n: u8| if plain { format!("\x1b[{n}~") } else { format!("\x1b[{n};{modifier}~") };
    let function = |c: char| if plain { format!("\x1bO{c}") } else { format!("\x1b[1;{modifier}{c}") };
    let escape = if m.alt { "\x1b" } else { "" };
    let text = match key.key.as_str() {
        "up" => letter('A'),
        "down" => letter('B'),
        "right" => letter('C'),
        "left" => letter('D'),
        "home" => letter('H'),
        "end" => letter('F'),
        "insert" => number(2),
        "delete" => number(3),
        "pageup" => number(5),
        "pagedown" => number(6),
        "f1" => function('P'),
        "f2" => function('Q'),
        "f3" => function('R'),
        "f4" => function('S'),
        "f5" => number(15),
        "f6" => number(17),
        "f7" => number(18),
        "f8" => number(19),
        "f9" => number(20),
        "f10" => number(21),
        "f11" => number(23),
        "f12" => number(24),
        "enter" => format!("{escape}\r"),
        "escape" => format!("{escape}\x1b"),
        "tab" if m.shift => "\x1b[Z".into(),
        "tab" => format!("{escape}\t"),
        "backspace" if m.control => format!("{escape}\x08"),
        "backspace" => format!("{escape}\x7f"),
        "space" if m.control => format!("{escape}\0"),
        "space" if m.alt => "\x1b ".into(),
        other => {
            let mut chars = other.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else { return None };
            if m.control {
                let code = match c.to_ascii_lowercase() {
                    c @ 'a'..='z' => c as u8 - b'a' + 1,
                    '@' | '2' => 0,
                    '[' | '3' => 0x1b,
                    '\\' | '4' => 0x1c,
                    ']' | '5' => 0x1d,
                    '^' | '6' => 0x1e,
                    '_' | '-' | '/' | '7' => 0x1f,
                    '8' => 0x7f,
                    _ => return None,
                };
                format!("{escape}{}", code as char)
            } else if m.alt {
                let typed = key.key_char.clone().filter(|_| !cfg!(target_os = "macos"));
                format!("\x1b{}", typed.unwrap_or_else(|| other.to_owned()))
            } else {
                // Ordinary text, which arrives through the input method.
                return None;
            }
        }
    };
    Some(text.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(key: &'static str) -> Option<String> {
        key_bytes(&Keystroke::parse(key).unwrap(), false).map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn keys_are_sent_as_xterm_does() {
        assert_eq!(bytes("ctrl-c").unwrap(), "\x03");
        assert_eq!(bytes("ctrl-[").unwrap(), "\x1b");
        assert_eq!(bytes("up").unwrap(), "\x1b[A");
        assert_eq!(bytes("ctrl-left").unwrap(), "\x1b[1;5D");
        assert_eq!(bytes("shift-tab").unwrap(), "\x1b[Z");
        assert_eq!(bytes("delete").unwrap(), "\x1b[3~");
        assert_eq!(bytes("ctrl-delete").unwrap(), "\x1b[3;5~");
        assert_eq!(bytes("alt-b").unwrap(), "\x1bb");
        assert_eq!(bytes("backspace").unwrap(), "\x7f");
        assert_eq!(bytes("a"), None, "text comes from the input method");
        assert_eq!(key_bytes(&Keystroke::parse("up").unwrap(), true).unwrap(), b"\x1bOA");
    }
}
