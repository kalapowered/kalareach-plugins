// SPDX-License-Identifier: Apache-2.0

#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    Text(String),
    /// In one piece, with the marks of a paste around it.
    Paste(String),
    Enter,
    /// Ctrl+X Ctrl+S: what waits goes in at once.
    SendNow,
    Esc,
    Up,
    Down,
    Left,
    Right,
    Tab,
    BackTab,
    Back,
    Ctrl(char),
}

/// The keys in what one read brought. How much came at once has a meaning: an Enter in one read
/// with words is a line break of a paste, and only an Enter alone sends.
pub fn read(chunk: &str) -> Vec<Key> {
    let mut keys = Vec::new();
    let mut rest = chunk;
    while !rest.is_empty() {
        let (key, length) = one(rest);
        rest = &rest[length..];
        match (keys.last_mut(), key) {
            (_, None) => {}
            (Some(Key::Text(words)), Some(Key::Text(more))) => words.push_str(&more),
            (_, Some(key)) => keys.push(key),
        }
    }
    if keys.iter().any(|key| matches!(key, Key::Text(_))) {
        for key in &mut keys {
            if *key == Key::Enter {
                *key = Key::Text("\n".into());
            }
        }
    }
    keys
}

fn one(text: &str) -> (Option<Key>, usize) {
    if let Some(paste) = text.strip_prefix("\x1b[200~") {
        let end = paste.find("\x1b[201~").unwrap_or(paste.len());
        return (Some(Key::Paste(paste[..end].replace('\r', "\n"))), (end + 12).min(text.len()));
    }
    let known = [
        ("\x18\x13", Key::SendNow),
        ("\x1b[A", Key::Up),
        ("\x1b[B", Key::Down),
        ("\x1b[C", Key::Right),
        ("\x1b[D", Key::Left),
        ("\x1b[Z", Key::BackTab),
        ("\r", Key::Enter),
        // Ctrl+J.
        ("\n", Key::Text("\n".into())),
        ("\t", Key::Tab),
        ("\x7f", Key::Back),
        ("\x08", Key::Back),
    ];
    if let Some((words, key)) = known.into_iter().find(|(words, _)| text.starts_with(words)) {
        return (Some(key), words.len());
    }
    if let Some(sequence) = text.strip_prefix("\x1b[") {
        let end = sequence.find(|last: char| ('@'..='~').contains(&last));
        return (None, end.map_or(text.len(), |end| end + 3));
    }
    let first = text.chars().next().unwrap_or_default();
    match first {
        '\x1b' => (Some(Key::Esc), 1),
        '\x01'..='\x1a' => (Some(Key::Ctrl((first as u8 + b'a' - 1) as char)), 1),
        first if first.is_control() => (None, first.len_utf8()),
        first => (Some(Key::Text(first.into())), first.len_utf8()),
    }
}
