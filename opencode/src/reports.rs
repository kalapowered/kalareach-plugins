// SPDX-License-Identifier: Apache-2.0

//! What OpenCode puts into its own queue for its model when something ends that ran in the
//! background: the report of a subagent, or what a command printed.

use crate::items::{BYTES, LINES, WORDS};
use kr_plugin::api::talk::{Ran, RunState, What};
use kr_plugin::text::{end_of, first_of, line, shown};
use serde_json::Value;

/// The row of such a message, as the history has it or the queue.
pub fn row(message: &Value) -> Option<What> {
    let about = &message["metadata"];
    let (what, icon, words) = match about["source"].as_str()? {
        "subagent" => ("Subagent", "run", true),
        "shell" => ("Command", "command", false),
        _ => return None,
    };
    let exit = about["exit"].as_i64().and_then(|exit| i32::try_from(exit).ok());
    let (state, how) = match about["state"].as_str()? {
        "completed" if exit.unwrap_or(0) == 0 => (RunState::Good, "finished"),
        "completed" | "error" => (RunState::Failed, "failed"),
        _ => (RunState::Stopped, "stopped"),
    };
    let about = line(message["description"].as_str().unwrap_or_default(), 100);
    let said = said(message);
    let (output, more) = match words {
        true => first_of(&said, WORDS),
        false => end_of(&said, BYTES, LINES),
    };
    Some(What::Ran(Ran {
        title: format!("{what} {how}: {about}"),
        state,
        output: output.to_owned(),
        more,
        exit,
        icon: icon.to_owned(),
        words,
        ..Ran::default()
    }))
}

/// All that it says, without the tag around it, which tells the model what it is about.
pub fn said(message: &Value) -> String {
    let text = shown(message["text"].as_str().unwrap_or_default());
    // The tag ends with the command or the task as it was written, which may have more lines.
    let about = format!("\"{}\">\n", message["description"].as_str().unwrap_or_default());
    let tagged = text.starts_with("<background-result ");
    let body = text.split_once(&about).or_else(|| text.split_once("\">\n")).filter(|_| tagged);
    let body = body.map_or(&*text, |(_, body)| body).trim_end();
    let body = body.strip_suffix("</background-result>").unwrap_or(body).trim_end();
    // The row of a command says it in its own way.
    let exit = message["metadata"]["exit"].as_i64().map(|exit| format!("Exit code: {exit}"));
    let body = exit.and_then(|exit| body.strip_suffix(&exit)).unwrap_or(body);
    body.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::{row, said};
    use kr_plugin::api::talk::{Ran, RunState, What};
    use serde_json::{Value, json};

    fn ran(message: &Value) -> Ran {
        match row(message) {
            Some(What::Ran(ran)) => ran,
            other => panic!("{other:?}"),
        }
    }

    /// The shapes that OpenCode 2.7.0 gave.
    #[test]
    fn says_how_a_command_in_the_background_ended() {
        let command = "echo \"a\">\n b; exit 3";
        let text = format!(
            "<background-result kind=\"shell\" id=\"sh_1\" state=\"completed\" \
             command=\"{command}\">\none\n\n\nExit code: 3\n</background-result>"
        );
        let about =
            json!({ "source": "shell", "shellID": "sh_1", "state": "completed", "exit": 3 });
        let ended = ran(&json!({ "text": text, "description": command, "metadata": about }));
        assert_eq!(ended.title, "Command failed: echo \"a\">");
        assert_eq!((ended.output.as_str(), ended.exit, ended.words), ("one", Some(3), false));
    }

    #[test]
    fn shows_a_report_from_its_start_and_gives_all_of_it() {
        let report = format!("## Orders\n\n{}Exit code: null", "Three wait.\n\n".repeat(1000));
        let of = |state: &str| {
            let text = format!(
                "<background-result kind=\"subagent\" sessionID=\"ses_2\" state=\"{state}\" \
                 description=\"Review the shop\">\n{report}\n</background-result>"
            );
            let about = json!({ "source": "subagent", "childID": "ses_2", "state": state });
            json!({ "text": text, "description": "Review the shop", "metadata": about })
        };
        let good = ran(&of("completed"));
        assert_eq!(good.title, "Subagent finished: Review the shop");
        assert!(good.words && good.more && good.output.starts_with("## Orders\n\nThree"));
        assert_eq!(said(&of("completed")), report);
        let stopped = ran(&of("cancelled"));
        assert_eq!(stopped.title, "Subagent stopped: Review the shop");
        assert_eq!((stopped.state, ran(&of("error")).state), (RunState::Stopped, RunState::Failed));
    }
}
