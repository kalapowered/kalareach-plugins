// SPDX-License-Identifier: Apache-2.0

//! Small things done to text.

use kr_plugin::text::short;

/// The first words of a reply as plain text, for the line under a session's name and a push.
pub fn first_words(reply: &str) -> String {
    let mut lines = reply.lines().map(|line| {
        let line = line.trim().trim_start_matches(['#', '>', '-', '*', ' ']);
        line.replace("**", "").replace('`', "")
    });
    short(&lines.find(|line| !line.is_empty()).unwrap_or_default(), 120)
}

pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_words_of_a_reply_are_plain() {
        assert_eq!(first_words("\n## **Done.** I made `a.py`.\nMore."), "Done. I made a.py.");
        assert_eq!(first_words("```\nls\n```"), "ls");
        assert_eq!(first_words(""), "");
    }
}
