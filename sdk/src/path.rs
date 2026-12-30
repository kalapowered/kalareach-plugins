// SPDX-License-Identifier: Apache-2.0

//! Paths of the computer that `kr` runs on. One module runs on all systems, so `std::path`, which
//! knows only the rules of the system that it was built for, would read `C:\Users` wrongly here.

use crate::api::Os;
use crate::instance::HERE;
use crate::text;

/// The rules of one system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Paths(pub Os);

/// Those of the computer that this instance runs on.
pub fn here() -> Paths {
    Paths(HERE.with(|here| here.host().os))
}

impl Paths {
    fn splits(self, byte: u8) -> bool {
        byte == b'/' || self.0 == Os::Windows && byte == b'\\'
    }

    fn separator(self) -> char {
        if self.0 == Os::Windows { '\\' } else { '/' }
    }

    /// How long the part is that no "..", however many, leads out of: "/", "C:\", "\\server\share\".
    fn root(self, path: &str) -> usize {
        let bytes = path.as_bytes();
        let split = |at: usize| bytes.get(at).is_some_and(|byte| self.splits(*byte));
        if self.0 != Os::Windows {
            return usize::from(split(0));
        }
        // "\\?\C:\" is "C:\" for a program that takes long paths.
        if let Some(rest) =
            path.strip_prefix(r"\\?\").filter(|rest| rest.as_bytes().get(1) == Some(&b':'))
        {
            return 4 + self.root(rest);
        }
        if split(0) && split(1) {
            let mut ends = (2..bytes.len()).filter(|at| split(*at));
            ends.next();
            return ends.next().map_or(bytes.len(), |end| end + 1);
        }
        match bytes {
            [drive, b':', ..] if drive.is_ascii_alphabetic() => 2 + usize::from(split(2)),
            _ => usize::from(split(0)),
        }
    }

    /// It says where it is by itself.
    pub fn is_full(self, path: &str) -> bool {
        let root = self.root(path);
        match self.0 {
            // "C:x" and "\x" depend on where a program is.
            Os::Windows => root > 1 && self.splits(path.as_bytes()[root - 1]) || root > 3,
            _ => root > 0,
        }
    }

    /// `name` as it is seen from `folder`.
    pub fn join(self, folder: &str, name: &str) -> String {
        if folder.is_empty() || self.is_full(name) {
            return name.to_owned();
        }
        let end = folder.as_bytes().last().is_some_and(|last| self.splits(*last));
        let between = if end { String::new() } else { self.separator().to_string() };
        format!("{folder}{between}{name}")
    }

    /// A path in full, as a program that works in `folder` means it. One that we can't be sure of
    /// stays as it is.
    pub fn resolved(self, path: &str, folder: &str) -> String {
        let unsure = path.starts_with('~') || path.trim() != path;
        if unsure || !self.is_full(folder) { path.to_owned() } else { self.join(folder, path) }
    }

    /// The address of a file: "file:///home/me/a%20b". None if the path isn't a full one.
    pub fn to_address(self, path: &str) -> Option<String> {
        if !self.is_full(path) {
            return None;
        }
        let path = path.strip_prefix(r"\\?\").unwrap_or(path);
        let slashes = if self.0 == Os::Windows { path.replace('\\', "/") } else { path.to_owned() };
        // "//server/share" names the server itself, and "C:/x" needs one more slash before it.
        let start = match slashes.strip_prefix("//") {
            Some(_) if self.0 == Os::Windows => "file:",
            _ if self.0 == Os::Windows => "file:///",
            _ => "file://",
        };
        let part = |part: &str| match part.ends_with(':') && self.0 == Os::Windows {
            true => part.to_owned(),
            false => text::percent(part),
        };
        let parts: Vec<_> = slashes.split('/').map(part).collect();
        Some(format!("{start}{}", parts.join("/")))
    }

    /// The path of such an address. None if it is another kind of address, or leads to another
    /// computer where a path can't.
    pub fn from_address(self, address: &str) -> Option<String> {
        let rest = address.strip_prefix("file:")?;
        let rest = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
        let (server, path) = match rest.strip_prefix("//") {
            Some(rest) => rest.split_at(rest.find('/')?),
            None => ("", rest),
        };
        let path = text::from_percent(path).filter(|path| !path.contains('\0'))?;
        let server = if server == "localhost" { "" } else { server };
        if self.0 != Os::Windows {
            return Some(path).filter(|path| server.is_empty() && self.is_full(path));
        }
        let path = match server {
            "" => path.strip_prefix('/')?.replace('/', "\\"),
            server => format!(r"\\{server}{}", path.replace('/', "\\")),
        };
        Some(path).filter(|path| self.is_full(path))
    }

    /// Without the separators at its end, unless it is only a root.
    fn trimmed(self, path: &str) -> &str {
        let root = self.root(path);
        let rest =
            path[root..].trim_end_matches(|sign: char| sign.is_ascii() && self.splits(sign as u8));
        &path[..root + rest.len()]
    }

    fn last_split(self, path: &str) -> Option<usize> {
        path.as_bytes().iter().rposition(|byte| self.splits(*byte))
    }

    /// The last part of it. None for a root.
    pub fn name(self, path: &str) -> Option<&str> {
        let path = self.trimmed(path);
        let rest = &path[self.root(path)..];
        let name = self.last_split(rest).map_or(rest, |at| &rest[at + 1..]);
        Some(name).filter(|name| !name.is_empty() && *name != "..")
    }

    /// The folder that it is in. None for a root and for a bare name.
    pub fn parent(self, path: &str) -> Option<&str> {
        let path = self.trimmed(path);
        let root = self.root(path);
        if path.len() == root {
            return None;
        }
        let end = self.last_split(&path[root..]).map_or(root, |at| root + at);
        Some(self.trimmed(&path[..end])).filter(|parent| !parent.is_empty())
    }

    /// The name without its last ending: "notes" of "notes.txt", ".zshrc" of ".zshrc".
    pub fn stem(self, path: &str) -> Option<&str> {
        let name = self.name(path)?;
        Some(name.rfind('.').filter(|at| *at > 0).map_or(name, |at| &name[..at]))
    }

    /// "txt" of "notes.txt".
    pub fn extension(self, path: &str) -> Option<&str> {
        let name = self.name(path)?;
        name.rfind('.').filter(|at| *at > 0).map(|at| &name[at + 1..])
    }

    /// What of it is below this folder: "src/main.rs" of "/work/src/main.rs" below "/work". Only by
    /// the letters: a link can still lead elsewhere, and ".." is not followed.
    pub fn below<'a>(self, path: &'a str, folder: &str) -> Option<&'a str> {
        let mut rest = self.parts(path);
        for part in self.parts(folder) {
            let (_, own) = rest.next()?;
            let same = match self.0 {
                Os::Windows => own.eq_ignore_ascii_case(part.1),
                _ => own == part.1,
            };
            if !same {
                return None;
            }
        }
        Some(rest.next().map_or("", |(at, _)| &path[at..]))
    }

    /// Each part of it and where it begins. A root is one, with "/" for whichever sign it has.
    fn parts(self, path: &str) -> impl Iterator<Item = (usize, &str)> {
        let root = self.root(path);
        let first = (root > 0).then(|| (0, path[..root].trim_end_matches(['/', '\\'])));
        let mut at = root;
        let rest = path[root..].split(move |sign: char| sign.is_ascii() && self.splits(sign as u8));
        let rest = rest.map(move |part| {
            let begins = at;
            at += part.len() + 1;
            (begins, part)
        });
        first.into_iter().chain(rest.filter(|(_, part)| !part.is_empty() && *part != "."))
    }

    /// With "~" for the person's own folder.
    pub fn short(self, path: &str, home: &str) -> String {
        match self.below(path, home) {
            Some("") => "~".to_owned(),
            Some(rest) => format!("~{}{rest}", self.separator()),
            None => path.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNIX: Paths = Paths(Os::Linux);
    const WINDOWS: Paths = Paths(Os::Windows);

    #[test]
    fn where_a_path_is() {
        assert!(UNIX.is_full("/a") && !UNIX.is_full("a") && !UNIX.is_full(r"C:\a"));
        for full in [r"C:\a", "C:/a", r"\\server\share\a", r"\\server\share", r"\\?\C:\a"] {
            assert!(WINDOWS.is_full(full), "{full}");
        }
        for not in ["a", r"\a", "C:a", "C:", ""] {
            assert!(!WINDOWS.is_full(not), "{not}");
        }
    }

    #[test]
    fn names_and_folders() {
        assert_eq!(UNIX.name("/a/b.txt/"), Some("b.txt"));
        assert_eq!(UNIX.name(r"/a/b\c"), Some(r"b\c"));
        assert_eq!(UNIX.name("/"), None);
        assert_eq!(UNIX.parent("/a/b"), Some("/a"));
        assert_eq!(UNIX.parent("/a"), Some("/"));
        assert_eq!(UNIX.parent("a"), None);
        assert_eq!(UNIX.parent("/"), None);
        assert_eq!(WINDOWS.name(r"C:\a/b.txt"), Some("b.txt"));
        assert_eq!(WINDOWS.parent(r"C:\a"), Some(r"C:\"));
        assert_eq!(WINDOWS.parent(r"\\server\share\a"), Some(r"\\server\share\"));
        assert_eq!(UNIX.stem("/a/b.tar.gz"), Some("b.tar"));
        assert_eq!(UNIX.stem("/a/.zshrc"), Some(".zshrc"));
        assert_eq!(UNIX.extension("/a/.zshrc"), None);
        assert_eq!(UNIX.extension("/a/b.tar.gz"), Some("gz"));
    }

    #[test]
    fn addresses_of_files() {
        for (paths, path, address) in [
            (UNIX, "/home/me/a b#1.txt", "file:///home/me/a%20b%231.txt"),
            (WINDOWS, r"C:\Users\me\ü.txt", "file:///C:/Users/me/%C3%BC.txt"),
            (WINDOWS, r"\\server\share\a", "file://server/share/a"),
        ] {
            assert_eq!(paths.to_address(path).as_deref(), Some(address));
            assert_eq!(paths.from_address(address).as_deref(), Some(path));
        }
        assert_eq!(UNIX.to_address("a"), None);
        assert_eq!(UNIX.from_address("file://server/a"), None);
        assert_eq!(UNIX.from_address("file://localhost/a"), Some("/a".to_owned()));
        assert_eq!(UNIX.from_address("https://x/a"), None);
        assert_eq!(UNIX.from_address("file:///a%00b"), None);
        assert_eq!(UNIX.resolved("b/c", "/a"), "/a/b/c");
        assert_eq!(UNIX.resolved("~/c", "/a"), "~/c");
        assert_eq!(WINDOWS.resolved(r"D:\x", r"C:\a"), r"D:\x");
    }

    #[test]
    fn joined_and_apart_again() {
        assert_eq!(UNIX.join("/a/", "b"), "/a/b");
        assert_eq!(UNIX.join("/a", "/b"), "/b");
        assert_eq!(WINDOWS.join(r"C:\a", "b"), r"C:\a\b");
        assert_eq!(UNIX.below("/a/b//c", "/a/b"), Some("c"));
        assert_eq!(UNIX.below("/a/bc", "/a/b"), None);
        assert_eq!(UNIX.below("/a/b", "/a/b/"), Some(""));
        assert_eq!(UNIX.below("/a/b/c d/e", "/a/b"), Some("c d/e"));
        assert_eq!(WINDOWS.below(r"c:\Users\me\x.txt", r"C:\users\Me"), Some("x.txt"));
        assert_eq!(UNIX.short("/home/me/x", "/home/me"), "~/x");
        assert_eq!(UNIX.short("/home/me", "/home/me"), "~");
        assert_eq!(UNIX.short("/home/meg", "/home/me"), "/home/meg");
    }
}
