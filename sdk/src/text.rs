// SPDX-License-Identifier: Apache-2.0

//! Small things done to text that more than one plugin needs.

use crate::api::CUT;
use crate::api::talk::FileRef;
use std::borrow::Cow;
use std::collections::BTreeMap;

mod closing;

pub use closing::closing_line;

/// The first line, at most this many characters, with "…" where something is left out.
pub fn line(text: &str, most: usize) -> String {
    short(text.lines().next().unwrap_or_default(), most)
}

/// At most this many characters, with "…" where something is left out.
pub fn short(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// The first words of a reply as plain text, for the line under a session's name and a push: without
/// the signs of Markdown, and a link or a picture as its text.
pub fn first_words(reply: &str) -> String {
    let lines = reply.lines().map(|line| line.trim().trim_start_matches(['#', '>', '-', '*', ' ']));
    short(&lines.map(unmarked).find(|line| !line.is_empty()).unwrap_or_default(), FIRST)
}

/// How many characters of a reply those are.
const FIRST: usize = 120;
/// No link has a longer text, in bytes. A line can be all brackets.
const LINKED: usize = 1000;

/// A line of Markdown as it reads, up to where [`FIRST`] cuts it.
fn unmarked(line: &str) -> String {
    let mut out = Vec::new();
    read(line, FIRST, true, &mut out);
    out.into_iter().map(|(sign, _)| sign).collect()
}

/// A sign of a text, and whether it is of its own words: not of code, nor of a link.
type Sign = (char, bool);

/// Reads a line of Markdown until there are more signs than `most`, and then only copies the rest.
fn read(line: &str, most: usize, own: bool, out: &mut Vec<Sign>) {
    let add = |out: &mut Vec<Sign>, text: &str, own| out.extend(text.chars().map(|c| (c, own)));
    let mut rest = line;
    while let Some(at) = rest.find(['`', '[', '*']).filter(|_| out.len() <= most) {
        add(out, &rest[..at], own);
        rest = &rest[at..];
        // Code in "``" can have a "`" in it.
        let ticks = rest.len() - rest.trim_start_matches('`').len();
        if let Some((text, behind)) = link(rest) {
            // It is a picture with this sign before it.
            if out.last().is_some_and(|(sign, _)| *sign == '!') {
                out.pop();
            }
            read(text, most, false, out);
            rest = behind;
        } else if ticks > 0 {
            let (marks, behind) = rest.split_at(ticks);
            rest = behind;
            if let Some((code, behind)) = behind.split_once(marks) {
                add(out, code, false);
                rest = behind;
            }
        } else {
            let bold = rest.starts_with("**");
            if !bold {
                add(out, &rest[..1], own);
            }
            rest = &rest[1 + usize::from(bold)..];
        }
    }
    add(out, rest, own);
}

/// The text of the `[text](address)` that this starts with, and what is behind it.
fn link(from: &str) -> Option<(&str, &str)> {
    let text = within(start_of(from, LINKED), '[', ']')?;
    let address = within(&from[text.len() + 2..], '(', ')')?;
    Some((text, &from[text.len() + address.len() + 4..]))
}

/// What is between the brackets that this starts with. There can be more of them inside.
fn within(from: &str, open: char, close: char) -> Option<&str> {
    let mut deep = 0;
    for (at, sign) in from.char_indices() {
        deep += i32::from(sign == open) - i32::from(sign == close);
        if deep <= 0 {
            return from[..at].strip_prefix(open);
        }
    }
    None
}

/// The start of a text, at most this many bytes.
pub fn start_of(text: &str, most: usize) -> &str {
    &text[..text.floor_char_boundary(most)]
}

/// The end of a text, at most this many bytes and lines, and whether something is left out.
pub fn end_of(text: &str, bytes: usize, lines: usize) -> (&str, bool) {
    let text = text.trim_end();
    let mut start = text.ceil_char_boundary(text.len().saturating_sub(bytes));
    if let Some((at, _)) = text[start..].rmatch_indices('\n').nth(lines.max(1) - 1) {
        start += at + 1;
    }
    (&text[start..], start > 0)
}

/// The name in brackets that stands for an attached file in what a person wrote. A file whose name was
/// taken got a number, as in `notes-2.txt`, and the text still says `notes.txt`.
pub fn mention(text: &str, file: &FileRef) -> Option<String> {
    let name = crate::path::here().name(&file.path).unwrap_or(&file.name);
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

/// Whether one of the files that came with these words has no name in brackets among them.
pub fn unnamed(text: &str, files: &[FileRef]) -> bool {
    // Each name in the text stands for one file only.
    let mut rest = text.to_owned();
    files.iter().any(|file| match mention(&rest, file) {
        Some(name) => {
            rest = rest.replacen(&name, "", 1);
            false
        }
        None => true,
    })
}

/// The words with each file that they name written as the program reads it.
pub fn with_files(text: &str, files: &[FileRef], write: impl Fn(&FileRef) -> String) -> String {
    // What no file has taken yet. A path can have brackets in it too, so none is looked for there.
    let mut rest = text.to_owned();
    let mut places = BTreeMap::new();
    for (i, file) in files.iter().enumerate() {
        let Some(name) = mention(&rest, file) else { continue };
        // Files that had the same name take one mention each.
        let shared = files[i + 1..].iter().any(|next| mention(&rest, next).as_ref() == Some(&name));
        let written = write(file);
        let most = if shared { 1 } else { usize::MAX };
        let found: Vec<usize> = rest.match_indices(&name).map(|(at, _)| at).take(most).collect();
        for at in found {
            rest.replace_range(at..at + name.len(), &"\0".repeat(name.len()));
            places.insert(at, (name.len(), written.clone()));
        }
    }
    let (mut whole, mut next) = (String::new(), 0);
    for (at, (length, written)) in places {
        whole.push_str(&text[next..at]);
        whole.push_str(&written);
        next = at + length;
    }
    whole.push_str(&text[next..]);
    whole
}

/// The text as it reads, without what tells a terminal how to show it.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\x1b') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let skip = match rest.chars().next() {
            // A control sequence ends at a letter or sign of this range.
            Some('[') => {
                let end = rest[1..].find(|c| matches!(c, '\x40'..='\x7e'));
                // Colour, weight, modes and clearing a line leave what follows where it is.
                // Anything else may put it somewhere else.
                if end.is_some_and(|end| !rest[1 + end..].starts_with(['m', 'K', 'h', 'l'])) {
                    out.push(' ');
                }
                end.map_or(rest.len(), |end| end + 2)
            }
            // A title or a link's target: up to BEL, or to the escape that ends it.
            Some(']' | 'P' | '^' | '_') => rest
                .find(['\x07', '\x1b'])
                .map_or(rest.len(), |end| end + usize::from(rest.as_bytes()[end] == 0x07)),
            // The choice of a character set has one more.
            Some('(' | ')') => rest.char_indices().nth(2).map_or(rest.len(), |(at, _)| at),
            Some(other) => other.len_utf8(),
            None => 0,
        };
        rest = &rest[skip..];
    }
    out.push_str(rest);
    out
}

/// A string that `kr` has cut because it was longer than was asked for: a picture in a transcript,
/// the output of a command. Two of them are the same if `bytes` and `hash` are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut<'a> {
    pub start: &'a str,
    /// The length of the whole string.
    pub bytes: u64,
    pub hash: &'a str,
    pub end: &'a str,
}

/// None: this string is whole.
pub fn cut(text: &str) -> Option<Cut<'_>> {
    let mut parts = text.split(CUT);
    let (start, note, end) = (parts.next()?, parts.next()?, parts.next()?);
    let (bytes, hash) = note.split_once(' ')?;
    let cut = Cut { start, bytes: bytes.parse().ok()?, hash, end };
    (parts.next().is_none() && hash.len() == 16).then_some(cut)
}

/// The text for a person: with "…" where something was cut out.
pub fn shown(text: &str) -> Cow<'_, str> {
    match cut(text) {
        Some(cut) => Cow::Owned(format!("{}…{}", cut.start, cut.end)),
        None => Cow::Borrowed(text),
    }
}

/// "2026-12-29T10:50:33.488Z" as milliseconds since 1970.
pub fn millis(time: &str) -> Option<u64> {
    let part = |from: usize, to: usize| time.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    let (hour, minute, second) = (part(11, 13)?, part(14, 16)?, part(17, 19)?);
    let thousandths = if time.get(19..20) == Some(".") { part(20, 23)? } else { 0 };
    // Days since 1970, counted in years that start in March so that the leap day comes last.
    let year = if month <= 2 { year - 1 } else { year };
    let in_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = 365 * year + year / 4 - year / 100 + year / 400 + in_year - 719_468;
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second;
    u64::try_from(seconds * 1000 + thousandths).ok()
}

/// The bytes as base64, for a `Basic` password or a picture in a request.
pub fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let all =
            part.iter().fold(0, |all, byte| all << 8 | u32::from(*byte)) << (8 * (3 - part.len()));
        for at in 0..4 {
            let sign = SIGNS[(all >> (18 - 6 * at) & 63) as usize];
            out.push(if at <= part.len() { char::from(sign) } else { '=' });
        }
    }
    out
}

/// The bytes of base64, also without the "=" at its end and with the signs of addresses. None if it
/// isn't any.
pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 2);
    for part in text.chunks(4) {
        let mut all = 0_u32;
        for sign in part {
            let six = match sign {
                b'A'..=b'Z' => sign - b'A',
                b'a'..=b'z' => sign - b'a' + 26,
                b'0'..=b'9' => sign - b'0' + 52,
                b'+' | b'-' => 62,
                b'/' | b'_' => 63,
                _ => return None,
            };
            all = all << 6 | u32::from(six);
        }
        if part.len() == 1 {
            return None;
        }
        let bytes = (all << (6 * (4 - part.len()))).to_be_bytes();
        out.extend(&bytes[1..part.len()]);
    }
    Some(out)
}

/// For one name or value in the query of an address, or one part of its path.
pub fn percent(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte.into());
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The text that [`percent`] was made of. None if that isn't text.
pub fn from_percent(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'%' => {
                let mut digit = || char::from(bytes.next()?).to_digit(16);
                (digit()? * 16 + digit()?) as u8
            }
            byte => byte,
        });
    }
    String::from_utf8(out).ok()
}

/// An address with these names and values in its query, behind those that it has.
pub fn with_query(address: &str, query: &[(&str, &str)]) -> String {
    let mut out = address.to_owned();
    for (name, value) in query {
        out.push(if out.contains('?') { '&' } else { '?' });
        out.push_str(&format!("{}={}", percent(name), percent(value)));
    }
    out
}

/// The keys to offer for a dialog that a program draws: the ones that every dialog takes, and what
/// its rows name.
pub fn dialog_keys<T: AsRef<str>>(rows: &[T]) -> Vec<String> {
    let mut keys: Vec<String> =
        ["up", "down", "left", "right", "enter", "esc"].map(str::to_owned).to_vec();
    let rows: Vec<_> = rows.iter().map(|row| row.as_ref().to_lowercase()).collect();
    let text: Vec<char> = rows.join("\n").chars().collect();
    // A screen that only waits for Enter numbers its notes, not its choices.
    let words: String = text.iter().filter(|c| !c.is_whitespace()).collect();
    let numbered = if words.contains("pressentertocontinue") { 0 } else { text.len() };
    let digits = (0..numbered).filter(|&at| {
        let starts = at == 0 || " \n❯›([".contains(text[at - 1]);
        let marked = text.get(at + 1).is_some_and(|c| ".):]".contains(*c));
        let ends = text.get(at + 2).is_none_or(|c| c.is_whitespace());
        starts && marked && ends && text[at].is_ascii_digit()
    });
    let mut digits: Vec<String> = digits.map(|at| text[at].to_string()).collect();
    digits.sort();
    digits.dedup();
    keys.append(&mut digits);
    let text: String = text.into_iter().collect();
    for (words, more) in [("y/n", &["y", "n"][..]), ("tab ", &["tab"]), ("space to", &["space"])] {
        if text.contains(words) {
            keys.extend(more.iter().map(|key| (*key).to_owned()));
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_long_is_cut_between_letters() {
        assert_eq!(line("äöü\nmore", 2), "äö…");
        assert_eq!(line("", 2), "");
        assert_eq!(start_of("aä", 2), "a");
        assert_eq!(end_of("one\ntwo\nthree\n", 100, 2), ("two\nthree", true));
        assert_eq!(end_of("one\ntwo", 100, 2), ("one\ntwo", false));
        assert_eq!(end_of("äb", 2, 9), ("b", true));
    }

    #[test]
    fn the_first_words_of_a_reply_are_plain() {
        for (reply, words) in [
            ("\n## **Done.** I made `a.py`.\nMore.", "Done. I made a.py."),
            ("```\nls\n```", "ls"),
            ("", ""),
            (
                "Created [tides.html](/tmp/tides2/tides.html) and more.",
                "Created tides.html and more.",
            ),
            ("- See [`a.py`](/w/a.py:3), [**b**](b_(1).md \"B\").", "See a.py, b."),
            ("![A chart](data:image/png;base64,AAAA) of tides", "A chart of tides"),
            ("Task [x] (done), a[0] and [open](never", "Task [x] (done), a[0] and [open](never"),
            ("Use `list[0](x)` or 2 * 3, not `2**3`.", "Use list[0](x) or 2 * 3, not 2**3."),
            ("[[1]](https://a.example/ä) is ü `open", "[1] is ü open"),
        ] {
            assert_eq!(first_words(reply), words);
        }
        // What is cut is what a person reads, so no half of a link is left.
        let long = format!("{} [the name of a file](/w/{})", "x".repeat(110), "y".repeat(5000));
        assert_eq!(first_words(&long), format!("{} the name …", "x".repeat(110)));
        // A line that is all brackets ends too.
        assert_eq!(first_words(&"[".repeat(100_000)), format!("{}…", "[".repeat(120)));
    }

    #[test]
    fn a_string_that_was_cut_says_so() {
        let text = "start\x00123456 0123456789abcdef\0end";
        let (start, hash, end) = ("start", "0123456789abcdef", "end");
        assert_eq!(cut(text), Some(Cut { start, bytes: 123_456, hash, end }));
        assert_eq!(shown(text), "start…end");
        for whole in ["whole", "a\0b", "a\0b\0c", "a\x0012 0123456789abcdef\0b\0c"] {
            assert_eq!((cut(whole), shown(whole).as_ref()), (None, whole));
        }
    }

    #[test]
    fn a_text_is_read_through_what_styles_and_places_it() {
        let printed = "\x1b]0;web\x07\x1b[2K\x1b(B\x1b[1mLocal:\x1b[0m http://\x1b[1mlocalhost\x1b[m\x1b[K:5173/\x1b[40Gready";
        assert_eq!(plain(printed), "Local: http://localhost:5173/ ready");
    }

    #[test]
    fn times_are_counted_from_1970() {
        assert_eq!(millis("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(millis("2026-12-29T10:50:33.488Z"), Some(1_798_541_433_488));
        assert_eq!(millis("2024-02-29T00:00:00Z"), Some(1_709_164_800_000));
        assert_eq!(millis("yesterday"), None);
    }

    #[test]
    fn base64_there_and_back() {
        for (bytes, text) in [
            ("", ""),
            ("a", "YQ=="),
            ("ab", "YWI="),
            ("abc", "YWJj"),
            ("opencode:x", "b3BlbmNvZGU6eA=="),
        ] {
            assert_eq!(base64(bytes.as_bytes()), text);
            assert_eq!(from_base64(text).as_deref(), Some(bytes.as_bytes()));
        }
        assert_eq!(base64(&[0xfb, 0xff]), "+/8=");
        assert_eq!(from_base64("-_8"), Some(vec![0xfb, 0xff]));
        assert_eq!(from_base64("YQ=x"), None);
        assert_eq!(from_base64("Y"), None);
    }

    #[test]
    fn addresses() {
        let address = with_query("http://127.0.0.1:1/x?a=1", &[("location[directory]", "/a b/ü&")]);
        assert_eq!(
            address,
            "http://127.0.0.1:1/x?a=1&location%5Bdirectory%5D=%2Fa%20b%2F%C3%BC%26"
        );
        assert_eq!(from_percent("%2Fa%20b%2F%C3%BC%26").as_deref(), Some("/a b/ü&"));
        assert_eq!(from_percent("50%"), None);
        assert_eq!(from_percent("%ff"), None);
    }

    #[test]
    fn a_dialog_offers_what_its_rows_name() {
        let rows = [" Do you want to go on? (y/n)", "❯ 1. Yes", "  2. No", " Tab to amend"];
        let keys = dialog_keys(&rows);
        assert_eq!(keys[6..], ["1", "2", "y", "n", "tab"]);
        let notes = [" 1. It can make mistakes.", " Press Enter to continue"];
        assert_eq!(dialog_keys(&notes).len(), 6);
    }
}
