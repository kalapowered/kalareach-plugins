// SPDX-License-Identifier: Apache-2.0

//! What OpenCode's screen shows: whether it takes a message now, or waits for something else.

use std::ops::RangeInclusive;

/// Whether the cursor stands in the box that takes a message: OpenCode draws a bar at its left and
/// closes it underneath with "╹▀▀▀", which a dialog on top of it cuts. `cursor`: row and column, while
/// it shows.
pub fn takes_a_message(rows: &[String], cursor: Option<(usize, usize)>) -> bool {
    let Some((row, column)) = cursor else { return false };
    let Some(line) = rows.get(row) else { return false };
    let Some(bar) = line.chars().take(column).position(|c| c == '┃') else { return false };
    for below in &rows[row + 1..] {
        match below.chars().nth(bar) {
            Some('┃') => {}
            Some('╹') => return below.chars().take(column).skip(bar + 1).all(|c| c == '▀'),
            _ => return false,
        }
    }
    false
}

/// Its offer of a subscription, once the free messages are used up, waits for nothing: the
/// conversation says why it stopped.
pub fn is_an_offer(rows: &[String]) -> bool {
    rows.iter().any(|row| row.contains("Free limit reached ") && row.trim_end().ends_with(" esc"))
}

/// The rows of the dialog in which OpenCode, of either version, waits for the person: a question,
/// or a request for permission. For one that nothing of ours follows, this is all that says so.
/// `cursor`: whether one shows.
pub fn dialog(rows: &[String], cursor: bool) -> Option<RangeInclusive<usize>> {
    let barred = |row: &String| row.trim_start().starts_with('┃');
    // At the bottom of the screen, where at most a line of status stands under it.
    let end = rows.iter().rposition(barred)?;
    if rows[end + 1..].iter().filter(|row| !row.trim().is_empty()).count() > 1 {
        return None;
    }
    let start = rows[..end].iter().rposition(|row| !barred(row)).map_or(0, |at| at + 1);
    let lines = rows[start..=end].iter().map(|row| row.trim_start().trim_start_matches('┃'));
    let squashed: Vec<String> = lines.map(|line| line.split_whitespace().collect()).collect();
    // A request for permission is headed "△", also where it asks why it is refused, in a box to
    // type in.
    let headed = squashed.iter().any(|words| words.starts_with('△'));
    // A list of choices ends with how to pick one, which a narrow screen cuts short, and the last
    // look over several answers with how to send them. None of these takes typing.
    let picks = squashed.iter().any(|words| {
        ["↑↓select", "selectenter", "entersubmit"].iter().any(|how| words.contains(how))
    });
    (headed || picks && !cursor).then_some(start..=end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(screen: &str) -> Vec<String> {
        screen.lines().map(str::to_owned).collect()
    }

    // As OpenCode 2.7 draws them, on 100 columns.
    #[test]
    fn knows_its_message_box_from_a_dialog() {
        let start = "
              ┃
              ┃  Ask anything… \"Fix a TODO in the codebase\"
              ┃
              ┃  Build · DeepSeek V4.1 Flash Free OpenCode
              ╹▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀
               /tmp/w                       shift+tab agents  ctrl+p commands";
        assert!(takes_a_message(&rows(start), Some((2, 17))));
        let help = "
                        Help                                         esc/enter
                        Press ctrl+p to see all available actions
              ┃  Ask anything… \"Fix a TODO in the codebase\"
              ╹▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀";
        assert!(!takes_a_message(&rows(help), None));
        // A list to pick from, on a screen so low that it lies over the box.
        let themes = "
                        Search themes                                    esc
              ┃         mercury
              ┃  Ask    monokai
              ┃         nord
              ╹▀▀▀▀▀▀    one-dark                                          ▀▀▀▀▀▀▀▀";
        assert!(!takes_a_message(&rows(themes), Some((1, 24))));
        assert!(!takes_a_message(&rows(themes), Some((3, 24))));
    }

    // As OpenCode 1.19 draws them, on 100 and on 44 columns.
    #[test]
    fn knows_the_dialogs_of_version_1() {
        let permission = "
     ▣  Build · asks
  ┃
  ┃  △ Permission required
  ┃    # Shell command
  ┃
  ┃  $ echo hi
  ┃
  ┃   Allow once   Allow always   Reject
  ┃
  ┃  ctrl+f fullscreen  ⇆ select  enter conf
  ┃";
        assert_eq!(dialog(&rows(permission), false), Some(2..=11));
        let question = "
     ▣  Build · asks
  ┃
  ┃  Which fruit?
  ┃
  ┃  1. Pear
  ┃  2. Apple
  ┃
  ┃  ↑↓ select  enter submit  esc dismiss
  ┃";
        assert!(dialog(&rows(question), false).is_some());
        // With a cursor it is what the person types, which may read like one.
        assert_eq!(dialog(&rows(question), true), None);
        let narrow = "
  ┃  Which fruit?
  ┃  1. Pear
  ┃  ↑↓ select  ente
  ┃";
        assert!(dialog(&rows(narrow), false).is_some());
        let why = "
  ┃  △ Reject permission
  ┃  Tell OpenCode what to do differently
  ┃
  ┃  enter confirm  esc cancel
  ┃";
        assert!(dialog(&rows(why), true).is_some());
        let review = "
  ┃   Fruit   Colour   Confirm
  ┃
  ┃  Review
  ┃  Fruit: Pear
  ┃
  ┃  ⇆ tab  enter submit  esc dismiss
  ┃";
        assert!(dialog(&rows(review), false).is_some());
        let box_ = "
  ┃  △ Permission required, said the person
  ┃
  ┃  Build · asks mock
  ╹▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀
   /tmp/work                  ctrl+p commands";
        assert_eq!(dialog(&rows(box_), true), None);
    }
}
