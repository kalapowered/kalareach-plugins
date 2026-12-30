// SPDX-License-Identifier: Apache-2.0

//! A change to a file as lines, as `kr` and the plugins show it.

/// A change that isn't made yet, as lines taken out and put in. The lines that both texts start
/// and end with stay, so that they aren't counted or read as a change.
pub fn change(old: &str, new: &str) -> String {
    // A line break that comes or goes is a change too: without it two lines become one, and what
    // was a comment can become a command. Only where both sides end with one does it say nothing.
    let ends = |text: &str| text.is_empty() || text.ends_with('\n');
    let both = ends(old) && ends(new);
    // Carriage returns say nothing where every line of both ends with one. Anywhere else they show.
    let all = |text: &str| text.matches('\n').count() == text.matches("\r\n").count();
    let dos = all(old) && all(new) && (old.contains('\n') || new.contains('\n'));
    let split = |text: &str| -> Vec<String> {
        if text.is_empty() {
            return Vec::new();
        }
        let text = if both { text.strip_suffix('\n').unwrap_or(text) } else { text };
        let line = |line: &str| match line.strip_suffix('\r').filter(|_| dos) {
            Some(line) => line.to_owned(),
            None => line.replace('\r', "\u{240d}"),
        };
        text.split('\n').map(line).collect()
    };
    let (old, new) = (split(old), split(new));
    let first = old.iter().zip(&new).take_while(|(old, new)| old == new).count();
    let ends = old[first..].iter().rev().zip(new[first..].iter().rev());
    let last = ends.take_while(|(old, new)| old == new).count();
    let marked = |mark: char, lines: &[String]| -> String {
        lines.iter().map(|line| format!("{mark}{line}\n")).collect()
    };
    [
        marked(' ', &old[..first]),
        marked('-', &old[first..old.len() - last]),
        marked('+', &new[first..new.len() - last]),
        marked(' ', &old[old.len() - last..]),
    ]
    .concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_that_stay_are_not_counted_as_a_change() {
        assert_eq!(change("a\nb\nc", "a\nB\nc"), " a\n-b\n+B\n c\n");
        assert_eq!(change("a\na", "a"), " a\n-a\n");
        assert_eq!(change("", "x\ny"), "+x\n+y\n");
        assert_eq!(change("", "x\ny\n"), "+x\n+y\n");
        assert_eq!(change("a\r\nb\r\n", "a\r\nc\r\n"), " a\n-b\n+c\n");
        // A line break alone comes or goes.
        assert_eq!(change("echo no #", "echo no #\n"), " echo no #\n+\n");
        assert_eq!(change("a\n", "a"), " a\n-\n");
        assert_eq!(change("\n", ""), "-\n");
        assert_eq!(change("sh\n", "sh\r\n"), "-sh\n+sh\u{240d}\n");
    }
}
