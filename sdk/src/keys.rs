// SPDX-License-Identifier: Apache-2.0

//! What a key is in a terminal.

/// The bytes of a key by its name: "enter", "ctrl+c", "shift+tab", "up", "f5", "a". None for a name
/// that isn't a key's. `app_cursor`: how the program wants its arrows, [`crate::View::app_cursor`].
pub fn bytes(key: &str, app_cursor: bool) -> Option<Vec<u8>> {
    // The last "+" may be the key itself.
    let split = key.char_indices().rev().skip(1).find(|(_, sign)| *sign == '+').map(|(at, _)| at);
    let (held, name) = split.map_or(("", key), |at| (&key[..at], &key[at + 1..]));
    let (mut shift, mut alt, mut ctrl) = (false, false, false);
    for one in held.split('+').filter(|one| !one.is_empty()) {
        match one {
            "shift" => shift = true,
            "alt" => alt = true,
            "ctrl" => ctrl = true,
            _ => return None,
        }
    }
    // As xterm counts what is held.
    let with = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
    let moves = |last: char| match with {
        1 if app_cursor => format!("\x1bO{last}"),
        1 => format!("\x1b[{last}"),
        _ => format!("\x1b[1;{with}{last}"),
    };
    let numbered = |number: u8| match with {
        1 => format!("\x1b[{number}~"),
        _ => format!("\x1b[{number};{with}~"),
    };
    let first_four = |last: char| match with {
        1 => format!("\x1bO{last}"),
        _ => format!("\x1b[1;{with}{last}"),
    };
    let sequence = match name {
        "up" => moves('A'),
        "down" => moves('B'),
        "right" => moves('C'),
        "left" => moves('D'),
        "home" => moves('H'),
        "end" => moves('F'),
        "insert" => numbered(2),
        "delete" => numbered(3),
        "pageup" => numbered(5),
        "pagedown" => numbered(6),
        "f1" => first_four('P'),
        "f2" => first_four('Q'),
        "f3" => first_four('R'),
        "f4" => first_four('S'),
        "f5" => numbered(15),
        "f6" => numbered(17),
        "f7" => numbered(18),
        "f8" => numbered(19),
        "f9" => numbered(20),
        "f10" => numbered(21),
        "f11" => numbered(23),
        "f12" => numbered(24),
        "tab" if shift => "\x1b[Z".to_owned(),
        _ => return plain(name, shift, alt, ctrl),
    };
    Some(sequence.into_bytes())
}

/// Keys that are one character, with Esc before it for Alt.
fn plain(name: &str, shift: bool, alt: bool, ctrl: bool) -> Option<Vec<u8>> {
    let key = match name {
        "enter" => '\r',
        "tab" => '\t',
        "esc" => '\x1b',
        "backspace" => '\x7f',
        "space" => ' ',
        _ => {
            let mut letters = name.chars();
            let letter = letters.next().filter(|letter| !letter.is_control())?;
            if letters.next().is_some() {
                return None;
            }
            letter
        }
    };
    let key = match key {
        '\x7f' if ctrl => '\x08',
        ' ' | '@' if ctrl => '\0',
        key if ctrl => match key.to_ascii_uppercase() {
            key @ ('A'..='Z' | '[' | '\\' | ']' | '^' | '_') => char::from(key as u8 & 0x1f),
            _ => return None,
        },
        key if shift => key.to_uppercase().next().unwrap_or(key),
        key => key,
    };
    let mut bytes = if alt { vec![0x1b] } else { Vec::new() };
    bytes.extend(key.encode_utf8(&mut [0; 4]).as_bytes());
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::bytes;

    #[test]
    fn keys_are_what_xterm_sends() {
        let is = |key, app, expected: &str| {
            assert_eq!(bytes(key, app).as_deref(), Some(expected.as_bytes()), "{key}");
        };
        is("enter", false, "\r");
        is("a", false, "a");
        is("ü", false, "ü");
        is("+", false, "+");
        is("ctrl+c", false, "\x03");
        is("ctrl+[", false, "\x1b");
        is("ctrl+space", false, "\0");
        is("alt+b", false, "\x1bb");
        is("shift+a", false, "A");
        is("shift+tab", false, "\x1b[Z");
        is("up", false, "\x1b[A");
        is("up", true, "\x1bOA");
        is("ctrl+left", true, "\x1b[1;5D");
        is("shift+f5", false, "\x1b[15;2~");
        is("f1", true, "\x1bOP");
        is("pagedown", false, "\x1b[6~");
        for no in ["", "ctrl+", "hyper+a", "enterr", "ctrl+1", "\x1b"] {
            assert_eq!(bytes(no, false), None, "{no:?}");
        }
    }
}
