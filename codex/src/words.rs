// SPDX-License-Identifier: Apache-2.0

//! What a person wrote, as Codex takes it.

use kr_plugin::api::talk::FileRef;
use kr_plugin::path;
use serde_json::{Value, json};

/// The words and pictures for Codex, and the pictures. A phone names each file in brackets where it
/// belongs. Any other file than a picture goes in as its path there, as when it is dragged into the
/// terminal.
pub fn input(text: &str, files: &[FileRef]) -> (Vec<Value>, Vec<FileRef>) {
    let (pictures, others): (Vec<FileRef>, Vec<FileRef>) =
        files.iter().cloned().partition(is_picture);
    let others: Vec<String> = others.into_iter().map(|file| file.path).collect();
    let mut words = with_files(text, &others, str::to_owned);
    for path in others {
        if !words.contains(&path) {
            if !words.is_empty() {
                words.push('\n');
            }
            words.push_str(&path);
        }
    }
    let pictured = pictures.iter().map(|file| json!({ "type": "localImage", "path": file.path }));
    let mut input: Vec<Value> = pictured.collect();
    if !words.is_empty() {
        input.insert(0, json!({ "type": "text", "text": words }));
    }
    (input, pictures)
}

fn is_picture(file: &FileRef) -> bool {
    let ending = path::here().extension(&file.path).unwrap_or_default().to_ascii_lowercase();
    file.mime.starts_with("image/")
        || matches!(ending.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp")
}

/// Puts the path of each attached file where its name stands in brackets, as `write` writes it.
/// Other brackets stay.
pub fn with_files(text: &str, files: &[String], write: impl Fn(&str) -> String) -> String {
    let mut text = text.to_owned();
    for (at, file) in files.iter().enumerate() {
        let Some(name) = mention(&text, file) else { continue };
        // Files that had the same name take one mention each.
        let next = files[at + 1..].iter().any(|next| mention(&text, next).as_ref() == Some(&name));
        text = match next {
            true => text.replacen(&name, &write(file), 1),
            false => text.replace(&name, &write(file)),
        };
    }
    text
}

/// The name in brackets that stands for an attached file. A file whose name was taken got a number,
/// as in `notes-2.txt`, and the text still says `notes.txt`.
pub fn mention(text: &str, file: &str) -> Option<String> {
    let name = path::here().name(file)?;
    let exact = format!("[{name}]");
    if text.contains(&exact) {
        return Some(exact);
    }
    let dot = name.rfind('.').filter(|&at| at > 0).unwrap_or(name.len());
    let (stem, extension) = name.split_at(dot);
    let (stem, number) = stem.rsplit_once('-')?;
    number.parse::<u16>().ok()?;
    let original = format!("[{stem}{extension}]");
    text.contains(&original).then_some(original)
}

/// The command in "/compact" or "/review the last change", but not in a path like "/tmp/a".
pub fn slash(text: &str) -> Option<&str> {
    let word = text.strip_prefix('/')?.split_whitespace().next()?;
    word.chars().all(|c| c.is_ascii_lowercase() || c == '-').then_some(word)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kr_plugin::file_ref;

    #[test]
    fn tells_a_command_from_a_path() {
        assert_eq!(slash("/compact"), Some("compact"));
        assert_eq!(slash("/review now"), Some("review"));
        assert_eq!(slash("/tmp/a is broken"), None);
        assert_eq!(slash("a /new"), None);
    }

    #[test]
    fn attaches_pictures_and_names_other_files() {
        let _kr = crate::begun();
        let (said, pictures) = input("look", &[file_ref("/x/a.png"), file_ref("/x/b.log")]);
        assert_eq!(said[0], json!({ "type": "text", "text": "look\n/x/b.log" }));
        assert_eq!(said[1], json!({ "type": "localImage", "path": "/x/a.png" }));
        assert_eq!(pictures, [file_ref("/x/a.png")]);
        let (named, _) = input("read [b.log] now", &[file_ref("/x/b.log")]);
        assert_eq!(named[0], json!({ "type": "text", "text": "read /x/b.log now" }));
        let twice = [file_ref("/x/b.log"), file_ref("/x/b-2.log")];
        let (named, _) = input("[b.log] or [b.log]", &twice);
        assert_eq!(named[0]["text"], "/x/b.log or /x/b-2.log");
    }
}
