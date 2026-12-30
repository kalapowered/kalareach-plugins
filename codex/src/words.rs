// SPDX-License-Identifier: Apache-2.0

//! What a person wrote, as Codex takes it.

use kr_plugin::api::talk::FileRef;
use kr_plugin::path;
use kr_plugin::text::with_files;
use serde_json::{Value, json};

/// The words and pictures for Codex, and the pictures. A phone names each file in brackets where it
/// belongs. Any other file than a picture goes in as its path there, as when it is dragged into the
/// terminal.
pub fn input(text: &str, files: &[FileRef]) -> (Vec<Value>, Vec<FileRef>) {
    let (pictures, others): (Vec<FileRef>, Vec<FileRef>) =
        files.iter().cloned().partition(is_picture);
    let mut words = with_files(text, &others, |file| file.path.clone());
    for FileRef { path, .. } in others {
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
        // A path has brackets of its own, which name no other file.
        let brackets = [file_ref("/x/b[1].log"), file_ref("/x/1")];
        let (named, _) = input("[b[1].log] and [1]", &brackets);
        assert_eq!(named[0]["text"], "/x/b[1].log and /x/1");
    }
}
