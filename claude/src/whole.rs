// SPDX-License-Identifier: Apache-2.0

//! All that a row opens to, read once more from the transcript.

use crate::transcript::Reading;
use kr_plugin::api::Did;
use kr_plugin::api::talk::{What, Why};
use kr_plugin::time::{Duration, timeout};
use kr_plugin::{fs, no};

/// How much is read at once.
const PART: u64 = 1024 * 1024;
/// The most of one line that is read. A line with pictures is long.
const LONGEST: usize = 16 * 1024 * 1024;
/// How long is looked for it. A phone gives up a little later.
const LOOKING: Duration = Duration::from_secs(15);

/// The whole output of a run, from the transcripts of its session, of which the last is the newest.
pub async fn output(transcripts: Vec<String>, item: String) -> Did {
    let look = async {
        for path in transcripts.iter().rev() {
            if let Some(text) = of(&item, &lines_about(path, &item).await) {
                return Did::Text { text };
            }
        }
        no(Why::Gone, "That output isn't there any more.")
    };
    timeout(LOOKING, look).await.unwrap_or_else(|_| no(Why::Other, "Finding that took too long."))
}

/// What the row opens to after these lines, which are all that there is about it.
pub fn of(item: &str, lines: &[Vec<u8>]) -> Option<String> {
    let mut reading = Reading::whole();
    let entries = lines.iter().flat_map(|line| reading.line(&String::from_utf8_lossy(line)));
    let outputs = entries.filter(|entry| entry.id == item).filter_map(|entry| match entry.what {
        // Even so there is a most of it.
        What::Ran(ran) if ran.words && ran.more => Some(ran.output + "\n\n…"),
        What::Ran(ran) => Some(ran.output),
        _ => None,
    });
    outputs.last().filter(|output| !output.is_empty())
}

/// The lines about a row, from the one that began it on. They are looked for from the end of the
/// file, because the row may be from before all that this instance has read.
async fn lines_about(path: &str, item: &str) -> Vec<Vec<u8>> {
    let begins = [format!("\"id\":\"{item}\""), format!("\"uuid\":\"{item}\"")];
    let goes_on =
        [format!("\"tool_use_id\":\"{item}\""), format!("<tool-use-id>{item}</tool-use-id>")];
    let mut end = fs::look(path).await.ok().flatten().map_or(0, |file| file.size);
    let mut found = Vec::new();
    // The end of a line that begins further up.
    let mut rest = Vec::new();
    while end > 0 {
        // Pictures, and no words of an agent. What is left of the line is no record, so nothing reads it.
        if rest.len() > LONGEST {
            rest.clear();
        }
        let from = end.saturating_sub(PART);
        let Some(mut part) = part(path, from, end).await else { break };
        part.append(&mut rest);
        end = from;
        let first = match from {
            0 => 0,
            _ => part.iter().position(|byte| *byte == b'\n').map_or(part.len(), |at| at + 1),
        };
        for line in part[first..].rsplit(|byte| *byte == b'\n') {
            let text = String::from_utf8_lossy(line);
            let has = |marks: &[String]| marks.iter().any(|mark| text.contains(mark));
            let begun = has(&begins);
            if begun || has(&goes_on) {
                found.push(line.to_vec());
            }
            if begun {
                end = 0;
                break;
            }
        }
        part.truncate(first);
        rest = part;
    }
    found.reverse();
    found
}

/// What stands between two places of a file.
async fn part(path: &str, from: u64, end: u64) -> Option<Vec<u8>> {
    let mut part = Vec::new();
    while let left @ 1.. = end - from - part.len() as u64 {
        let (_, more) = fs::read_part(path, from + part.len() as u64, left as u32).await.ok()?;
        if more.is_empty() {
            return None;
        }
        part.extend(more);
    }
    Some(part)
}
